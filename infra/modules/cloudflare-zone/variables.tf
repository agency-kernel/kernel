# Inputs of the zone-level Cloudflare rulesets of ADR 027. A zone has one ruleset per phase, so one root applies
# this module for the zone, with every environment's hostname in it (infra/envs/zone).

variable "zone_id" {
  description = "Id of the Cloudflare zone."
  type        = string
}

variable "name" {
  description = "Prefix of ruleset names, e.g. \"ap\"."
  type        = string
}

variable "managed_ruleset_ids" {
  description = "WAF managed rulesets to deploy on the zone. Default: the Cloudflare Free Managed Ruleset (free plan, ADR 027)."
  type        = list(string)
  default     = ["77454fe2d30c4220b5701f6fdfb893ba"]

  validation {
    condition     = length(var.managed_ruleset_ids) > 0
    error_message = "managed_ruleset_ids: at least one managed ruleset (the WAF is part of the edge, ADR 027)."
  }
}

variable "origin_header_name" {
  description = "Name of the request header the app requires on every request (set by Cloudflare only)."
  type        = string

  validation {
    condition     = can(regex("^[A-Za-z0-9-]{1,64}$", var.origin_header_name))
    error_message = "origin_header_name: letters, digits and dashes."
  }
}

variable "origin_header_values" {
  description = "Hostname => origin header value for that environment's app (a random secret, the same one its app is given). Never in code."
  type        = map(string)
  sensitive   = true

  validation {
    condition     = length(var.origin_header_values) > 0 && alltrue([for v in values(var.origin_header_values) : length(v) >= 32])
    error_message = "origin_header_values: at least one hostname, each value at least 32 characters of a random secret."
  }
}
