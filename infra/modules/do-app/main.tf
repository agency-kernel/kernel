# DigitalOcean side of ADR 027: App Platform app (api, worker, migrate from one image), Managed Postgres 17 with
# trusted sources only, a PgBouncer pool in transaction mode, and optionally the account's registry.
#
# Gap: the app is not attached to the VPC yet, so it reaches the database on its public endpoint (TLS,
# sslmode=verify-full, the firewall trusts only this app). The VPC holds the database for when App Platform's VPC
# egress is wired here (infra/README.md "Not covered yet").

locals {
  roles = ["api", "worker", "migrate"]

  run_command = { for r in local.roles : r => format(var.run_command_format, r) }

  # Keys of the secret maps are not secret; the values stay sensitive (each env block reads its value by key).
  shared_secret_keys  = nonsensitive(toset(keys(var.shared_secret_env)))
  api_secret_keys     = nonsensitive(toset(keys(var.api_secret_env)))
  migrate_secret_keys = nonsensitive(toset(keys(var.migrate_secret_env)))
  plain_keys          = toset(keys(var.env))

  # Managed Postgres allows 25 backend connections per GiB of node memory, 3 of them reserved (DigitalOcean docs,
  # to confirm when the size is bought). Every pool and every direct connection (migrate) shares this limit.
  db_memory_gib       = tonumber(regex("([0-9]+)gb$", var.db_size)[0])
  db_connection_limit = 25 * local.db_memory_gib - 3
}

resource "digitalocean_container_registry" "this" {
  count = var.create_registry ? 1 : 0

  name                   = var.registry_name
  subscription_tier_slug = var.registry_tier
  region                 = var.db_region

  # The one registry of the account: every environment's images. Destroying it is never a side effect of a plan.
  lifecycle {
    prevent_destroy = true
  }
}

resource "digitalocean_vpc" "this" {
  name   = "${var.name}-vpc"
  region = var.db_region
}

resource "digitalocean_database_cluster" "this" {
  name                 = "${var.name}-pg"
  engine               = "pg"
  version              = "17"
  size                 = var.db_size
  region               = var.db_region
  node_count           = var.db_node_count
  private_network_uuid = digitalocean_vpc.this.id
  tags                 = var.tags

  maintenance_window {
    day  = var.db_maintenance_day
    hour = var.db_maintenance_hour
  }

  # Tenant data: a plan that would destroy or replace the cluster fails instead (remove this line on purpose only).
  lifecycle {
    prevent_destroy = true
  }
}

resource "digitalocean_database_db" "app" {
  cluster_id = digitalocean_database_cluster.this.id
  name       = var.db_name
}

# Roles (owner, restricted app role without BYPASSRLS) are created by SQL, not here: their passwords would land in
# the state, and their properties are asserted by a CI test (ADR 027 Enforcement). The pool uses inbound users.
resource "digitalocean_database_connection_pool" "app" {
  cluster_id = digitalocean_database_cluster.this.id
  name       = "${var.db_name}-pool"
  mode       = "transaction"
  size       = var.db_pool_size
  db_name    = digitalocean_database_db.app.name

  lifecycle {
    precondition {
      condition     = var.db_pool_size <= local.db_connection_limit - 3
      error_message = "db_pool_size must leave room under the cluster's connection limit (25 per GiB minus 3 reserved) for the migrate job's direct connections (3)."
    }
  }
}

# Trusted sources: the app, plus explicit addresses only. Reviewed in every plan (ADR 027 Enforcement).
resource "digitalocean_database_firewall" "this" {
  cluster_id = digitalocean_database_cluster.this.id

  rule {
    type  = "app"
    value = digitalocean_app.this.id
  }

  dynamic "rule" {
    for_each = toset(var.db_extra_trusted_ips)
    content {
      type  = "ip_addr"
      value = rule.value
    }
  }
}

resource "digitalocean_app" "this" {
  spec {
    name   = var.name
    region = var.app_region

    dynamic "domain" {
      for_each = var.domain == "" ? [] : [var.domain]
      content {
        name = domain.value
        type = "PRIMARY"
      }
    }

    ingress {
      rule {
        component {
          name = "api"
        }
        match {
          path {
            prefix = "/"
          }
        }
      }
    }

    service {
      name               = "api"
      instance_count     = var.api_instance_count
      instance_size_slug = var.api_instance_size
      http_port          = var.http_port
      run_command        = local.run_command["api"]

      image {
        registry_type = "DOCR"
        repository    = var.image_repository
        tag           = var.image_tag
        deploy_on_push {
          enabled = false
        }
      }

      # Traffic only reaches an instance whose database is reachable and packs are loaded.
      health_check {
        http_path             = "/readyz"
        initial_delay_seconds = 10
        period_seconds        = 10
        timeout_seconds       = 3
        failure_threshold     = 3
      }

      dynamic "env" {
        for_each = var.env
        content {
          key   = env.key
          value = env.value
          scope = "RUN_TIME"
          type  = "GENERAL"
        }
      }

      dynamic "env" {
        for_each = local.shared_secret_keys
        content {
          key   = env.value
          value = var.shared_secret_env[env.value]
          scope = "RUN_TIME"
          type  = "SECRET"
        }
      }

      dynamic "env" {
        for_each = local.api_secret_keys
        content {
          key   = env.value
          value = var.api_secret_env[env.value]
          scope = "RUN_TIME"
          type  = "SECRET"
        }
      }
    }

    worker {
      name               = "worker"
      instance_count     = 1
      instance_size_slug = var.worker_instance_size
      run_command        = local.run_command["worker"]

      image {
        registry_type = "DOCR"
        repository    = var.image_repository
        tag           = var.image_tag
        deploy_on_push {
          enabled = false
        }
      }

      dynamic "env" {
        for_each = var.env
        content {
          key   = env.key
          value = env.value
          scope = "RUN_TIME"
          type  = "GENERAL"
        }
      }

      dynamic "env" {
        for_each = local.shared_secret_keys
        content {
          key   = env.value
          value = var.shared_secret_env[env.value]
          scope = "RUN_TIME"
          type  = "SECRET"
        }
      }
    }

    # Runs before every deploy; a failure stops the deploy (ADR 027 point 1). The only holder of the owner role.
    job {
      name               = "migrate"
      kind               = "PRE_DEPLOY"
      instance_count     = 1
      instance_size_slug = var.migrate_instance_size
      run_command        = local.run_command["migrate"]

      image {
        registry_type = "DOCR"
        repository    = var.image_repository
        tag           = var.image_tag
        deploy_on_push {
          enabled = false
        }
      }

      dynamic "env" {
        for_each = var.env
        content {
          key   = env.key
          value = env.value
          scope = "RUN_TIME"
          type  = "GENERAL"
        }
      }

      dynamic "env" {
        for_each = local.migrate_secret_keys
        content {
          key   = env.value
          value = var.migrate_secret_env[env.value]
          scope = "RUN_TIME"
          type  = "SECRET"
        }
      }
    }
  }

  lifecycle {
    precondition {
      condition = alltrue([
        for pair in [
          [local.plain_keys, local.shared_secret_keys],
          [local.plain_keys, local.api_secret_keys],
          [local.plain_keys, local.migrate_secret_keys],
          [local.shared_secret_keys, local.api_secret_keys],
        ] : length(setintersection(pair[0], pair[1])) == 0
      ])
      error_message = "A variable name is in two of env, shared_secret_env, api_secret_env, migrate_secret_env: each name goes in one map (secrets in a secret map only)."
    }
  }
}
