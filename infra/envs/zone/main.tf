module "zone" {
  source = "../../modules/cloudflare-zone"

  name    = "ap"
  zone_id = var.cloudflare_zone_id

  origin_header_name   = var.origin_header_name
  origin_header_values = var.origin_header_values
}

output "origin_header_hosts" {
  description = "Hostnames that get the origin header."
  value       = module.zone.origin_header_hosts
}
