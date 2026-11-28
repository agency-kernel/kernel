# Cloudflare side of ADR 027, per environment: proxied DNS to the origin and Access with MFA. The zone-level
# rulesets (WAF managed rules, the origin header) are one per phase per zone, so they live in modules/cloudflare-zone,
# applied once for the zone by infra/envs/zone, never by an environment root.

locals {
  access_enabled = length(var.access_hostnames) > 0

  access_include = concat(
    [for e in var.access_allowed_emails : { email = { email = e } }],
    [for d in var.access_allowed_email_domains : { email_domain = { domain = d } }],
  )
}

resource "cloudflare_dns_record" "this" {
  for_each = var.records

  zone_id = var.zone_id
  name    = each.key
  type    = "CNAME"
  content = each.value
  proxied = true
  ttl     = 1 # automatic; required for proxied records
  comment = "${var.name}: managed by infra/ (ADR 027)"
}

resource "cloudflare_zero_trust_access_policy" "allow" {
  count = local.access_enabled ? 1 : 0

  account_id = var.account_id
  name       = "${var.name} allowed people, MFA"
  decision   = "allow"
  include    = local.access_include
  require    = [{ auth_method = { auth_method = "mfa" } }]

  lifecycle {
    precondition {
      condition     = length(local.access_include) > 0
      error_message = "Access is enabled but nobody is allowed: set access_allowed_emails or access_allowed_email_domains."
    }
  }
}

resource "cloudflare_zero_trust_access_application" "this" {
  for_each = toset(var.access_hostnames)

  account_id       = var.account_id
  name             = "${var.name} ${each.value}"
  domain           = each.value
  type             = "self_hosted"
  session_duration = var.access_session_duration

  policies = [
    {
      id         = cloudflare_zero_trust_access_policy.allow[0].id
      precedence = 1
    }
  ]
}
