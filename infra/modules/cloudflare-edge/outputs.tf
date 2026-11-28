output "hostnames" {
  description = "Proxied hostnames."
  value       = keys(cloudflare_dns_record.this)
}

output "access_application_ids" {
  description = "Access application id per protected hostname."
  value       = { for h, app in cloudflare_zero_trust_access_application.this : h => app.id }
}
