output "app_id" {
  description = "Id of the App Platform app."
  value       = digitalocean_app.this.id
}

output "origin_hostname" {
  description = "The app's own *.ondigitalocean.app hostname: the target of the proxied DNS record."
  value       = trimsuffix(trimprefix(digitalocean_app.this.default_ingress, "https://"), "/")
}

output "db_cluster_id" {
  description = "Id of the database cluster."
  value       = digitalocean_database_cluster.this.id
}

output "db_host" {
  description = "Public host of the database cluster: the one the app reaches today (not in the VPC yet), with sslmode=verify-full; only this app is a trusted source."
  value       = digitalocean_database_cluster.this.host
}

output "db_pool_host" {
  description = "Public host of the PgBouncer pool (the app's DATABASE_URL host today), with sslmode=verify-full."
  value       = digitalocean_database_connection_pool.app.host
}

output "db_private_host" {
  description = "Private (VPC) host of the database cluster. Not reachable from the app until it is attached to the VPC."
  value       = digitalocean_database_cluster.this.private_host
}

output "db_pool_private_host" {
  description = "Private (VPC) host of the PgBouncer pool. Not reachable from the app until it is attached to the VPC."
  value       = digitalocean_database_connection_pool.app.private_host
}

output "db_pool_port" {
  description = "Port of the PgBouncer pool."
  value       = digitalocean_database_connection_pool.app.port
}

output "registry_endpoint" {
  description = "Endpoint of the registry, when this environment created it."
  value       = var.create_registry ? digitalocean_container_registry.this[0].endpoint : null
}
