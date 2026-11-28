# Zone-level rulesets of ADR 027: WAF managed rules and the origin secret header, so the *.ondigitalocean.app
# address cannot bypass the edge (the app refuses requests without it). One entrypoint ruleset per phase per zone:
# this module owns both phases for the whole zone, one rule per environment hostname.

locals {
  # Hostnames are not secret; the header values stay sensitive.
  origin_hosts = sort(nonsensitive(keys(var.origin_header_values)))
}

resource "cloudflare_ruleset" "waf_managed" {
  zone_id     = var.zone_id
  name        = "${var.name} WAF managed rules"
  description = "Managed rulesets deployed on the zone (ADR 027)"
  kind        = "zone"
  phase       = "http_request_firewall_managed"

  rules = [
    for id in var.managed_ruleset_ids : {
      action            = "execute"
      action_parameters = { id = id }
      expression        = "true"
      description       = "Execute managed ruleset ${id}"
      enabled           = true
    }
  ]
}

# Set late, after every other transform. "set" replaces a value a client may have sent, so a client cannot supply
# its own; each hostname gets its own environment's value.
resource "cloudflare_ruleset" "origin_header" {
  zone_id     = var.zone_id
  name        = "${var.name} origin header"
  description = "Adds the origin secret header each app requires (ADR 027)"
  kind        = "zone"
  phase       = "http_request_late_transform"

  rules = [
    for h in local.origin_hosts : {
      action      = "rewrite"
      expression  = "(http.host eq \"${h}\")"
      description = "Set the origin header for ${h}"
      enabled     = true
      action_parameters = {
        headers = {
          (var.origin_header_name) = {
            operation = "set"
            value     = var.origin_header_values[h]
          }
        }
      }
    }
  ]
}
