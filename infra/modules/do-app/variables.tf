# Inputs of the DigitalOcean side of ADR 027: one image, three roles, Managed Postgres 17, the registry.
# No secret has a default; every secret is a sensitive variable set outside the code (TF_VAR_* or a secret store).

variable "name" {
  description = "Prefix of every resource name, e.g. \"ap-staging\"."
  type        = string

  validation {
    condition     = can(regex("^[a-z][a-z0-9-]{1,30}[a-z0-9]$", var.name))
    error_message = "name: lowercase letters, digits and dashes, 3 to 32 characters."
  }
}

variable "app_region" {
  description = "App Platform region slug (EU only, ADR 027)."
  type        = string
  default     = "fra"

  validation {
    condition     = contains(["fra", "ams"], var.app_region)
    error_message = "app_region: an EU-hosted App Platform region (fra, ams)."
  }
}

variable "db_region" {
  description = "Region slug of the database cluster and its VPC; the same datacentre as app_region."
  type        = string
  default     = "fra1"

  validation {
    condition     = can(regex("^(fra|ams)[0-9]$", var.db_region))
    error_message = "db_region: an EU datacentre slug (fra1, ams3)."
  }
}

# --- image -------------------------------------------------------------------

variable "registry_name" {
  description = "Name of the DigitalOcean Container Registry the image is pulled from (one registry per account)."
  type        = string
}

variable "create_registry" {
  description = "Create the registry here. A DigitalOcean account has one registry: exactly one environment creates it."
  type        = bool
  default     = false
}

variable "registry_tier" {
  description = "Registry subscription tier slug, when create_registry is true."
  type        = string
  default     = "basic"

  validation {
    condition     = contains(["starter", "basic", "professional"], var.registry_tier)
    error_message = "registry_tier: starter, basic or professional."
  }
}

variable "image_repository" {
  description = "Repository of the image inside the registry."
  type        = string
  default     = "platform"
}

variable "image_tag" {
  description = "Tag of the one image promoted dev -> staging -> prod (ADR 027 point 7). Never \"latest\"."
  type        = string

  validation {
    condition     = var.image_tag != "latest" && length(var.image_tag) > 0
    error_message = "image_tag: a fixed tag (the promoted build), not \"latest\"."
  }
}

variable "run_command_format" {
  description = "Command of each role; %s is replaced by api, worker or migrate."
  type        = string
  default     = "server --role %s"

  validation {
    condition     = strcontains(var.run_command_format, "%s")
    error_message = "run_command_format must contain %s (the role)."
  }
}

# --- components --------------------------------------------------------------

variable "api_instance_count" {
  description = "Instances of the api component (ADR 027: 2-3 in prod)."
  type        = number
  default     = 2

  validation {
    condition     = var.api_instance_count >= 1 && var.api_instance_count <= 3
    error_message = "api_instance_count: 1 to 3."
  }
}

variable "api_instance_size" {
  description = "Instance size slug of the api component."
  type        = string
  default     = "apps-s-1vcpu-1gb"
}

variable "worker_instance_size" {
  description = "Instance size slug of the worker component (always 1 instance, ADR 027)."
  type        = string
  default     = "apps-s-1vcpu-1gb"
}

variable "migrate_instance_size" {
  description = "Instance size slug of the migrate pre-deploy job."
  type        = string
  default     = "apps-s-1vcpu-0.5gb"
}

variable "http_port" {
  description = "Port the api listens on inside the container (its LISTEN address)."
  type        = number
  default     = 8080
}

variable "domain" {
  description = "Public hostname of the api behind Cloudflare, e.g. \"app.example.org\". Empty: no custom domain."
  type        = string
  default     = ""
}

variable "env" {
  description = "Plain (non-secret) environment variables of every role. Names must be declared in config/env.yaml."
  type        = map(string)
  default     = {}
}

variable "shared_secret_env" {
  description = "Secret environment variables of the api and the worker (e.g. DATABASE_URL with the restricted app role)."
  type        = map(string)
  default     = {}
  sensitive   = true
}

variable "api_secret_env" {
  description = "Secret environment variables of the api only (e.g. the origin header value: the worker serves no requests)."
  type        = map(string)
  default     = {}
  sensitive   = true
}

variable "migrate_secret_env" {
  description = "Secret environment variables of the migrate job only (e.g. DATABASE_URL with the owner role: the only holder of it, ADR 027)."
  type        = map(string)
  default     = {}
  sensitive   = true
}

# --- database ----------------------------------------------------------------

variable "db_size" {
  description = "Size slug of each database node (ADR 027 cost table: db-s-1vcpu-2gb MVP, db-s-2vcpu-4gb prod)."
  type        = string
  default     = "db-s-1vcpu-2gb"

  validation {
    condition     = can(regex("^db-[a-z0-9-]+-[0-9]+gb$", var.db_size))
    error_message = "db_size: a Managed Postgres size slug ending in its memory, e.g. db-s-1vcpu-2gb (the pool bound reads it)."
  }
}

variable "db_node_count" {
  description = "Database nodes: 1 = primary only, 2 = primary and a standby (prod, ADR 027 point 3)."
  type        = number
  default     = 1

  validation {
    condition     = var.db_node_count >= 1 && var.db_node_count <= 3
    error_message = "db_node_count: 1 to 3."
  }
}

variable "db_name" {
  description = "Name of the app database inside the cluster."
  type        = string
  default     = "platform"
}

variable "db_pool_size" {
  description = "Backend connections of the PgBouncer pool (transaction mode, ADR 027 point 3). Bounded by the cluster's connection limit (25 per GiB of node memory minus 3 reserved) less 3 for the migrate job: 19 on 1 GiB, 44 on 2 GiB, 94 on 4 GiB."
  type        = number
  default     = 15

  validation {
    condition     = var.db_pool_size >= 1
    error_message = "db_pool_size: at least 1 (the upper bound follows db_size, checked on the pool)."
  }
}

variable "db_extra_trusted_ips" {
  description = "Addresses allowed to reach the database besides the app (e.g. a bastion's fixed address). Never an open range."
  type        = list(string)
  default     = []

  validation {
    condition = alltrue([
      for ip in var.db_extra_trusted_ips : !contains(["0.0.0.0/0", "::/0", "0.0.0.0"], ip)
    ])
    error_message = "db_extra_trusted_ips: an open range would make the database public (ADR 027: trusted sources only)."
  }
}

variable "db_maintenance_day" {
  description = "Weekday of the database maintenance window."
  type        = string
  default     = "sunday"
}

variable "db_maintenance_hour" {
  description = "Start of the database maintenance window, UTC, HH:MM:SS."
  type        = string
  default     = "03:00:00"
}

variable "tags" {
  description = "Tags on every taggable resource."
  type        = list(string)
  default     = []
}
