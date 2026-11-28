# The zone's rulesets: one root for the zone, because Cloudflare allows one ruleset per phase per zone and the
# environment roots share the zone (infra/README.md "One zone, one owner of its rulesets").

variable "cloudflare_zone_id" {
  type = string
}

variable "origin_header_name" {
  description = "Header the apps require; each environment's value is in origin_header_values."
  type        = string
  default     = "X-Origin-Secret"
}

# --- secret: set outside git (TF_VAR_origin_header_values), never in a tfvars file in the repo ---

variable "origin_header_values" {
  description = "Hostname of each environment => that environment's origin header value (the one its app is given)."
  type        = map(string)
  sensitive   = true
}
