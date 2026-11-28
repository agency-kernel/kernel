module "app" {
  source = "../../modules/do-app"

  name            = "ap-staging"
  registry_name   = var.registry_name
  create_registry = var.create_registry
  image_tag       = var.image_tag
  domain          = var.hostname

  api_instance_count   = var.api_instance_count
  api_instance_size    = var.api_instance_size
  worker_instance_size = var.worker_instance_size
  db_size              = var.db_size
  db_node_count        = var.db_node_count

  env = var.env

  shared_secret_env = {
    DATABASE_URL = var.app_database_url
  }
  api_secret_env = {
    (var.origin_secret_env_name) = var.origin_header_value
  }
  migrate_secret_env = {
    DATABASE_URL = var.owner_database_url
  }

  tags = ["ap", "staging"]
}

module "edge" {
  source = "../../modules/cloudflare-edge"

  name       = "ap-staging"
  account_id = var.cloudflare_account_id
  zone_id    = var.cloudflare_zone_id
  records    = { (var.hostname) = module.app.origin_hostname }

  access_hostnames             = var.access_whole_host ? distinct(concat([var.hostname], var.access_hostnames)) : var.access_hostnames
  access_allowed_emails        = var.access_allowed_emails
  access_allowed_email_domains = var.access_allowed_email_domains
}

output "origin_hostname" {
  description = "The app's own hostname, target of the proxied DNS record."
  value       = module.app.origin_hostname
}

output "db_pool_host" {
  description = "Host for the app's DATABASE_URL today (public endpoint, sslmode=verify-full; the app is not in the VPC yet)."
  value       = module.app.db_pool_host
}
