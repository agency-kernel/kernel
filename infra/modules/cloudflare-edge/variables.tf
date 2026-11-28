# Inputs of the per-environment Cloudflare side of ADR 027: DNS and Access.

variable "account_id" {
  description = "Cloudflare account id (not secret; needed for Access)."
  type        = string
}

variable "zone_id" {
  description = "Id of the Cloudflare zone that holds the hostnames."
  type        = string
}

variable "records" {
  description = "Proxied CNAME records: hostname (FQDN) => origin hostname (e.g. the app's *.ondigitalocean.app host)."
  type        = map(string)

  validation {
    condition     = length(var.records) > 0
    error_message = "records: at least one hostname."
  }
}

variable "access_hostnames" {
  description = "Hostnames put behind Cloudflare Access (every hostname of a non-prod env; admin consoles in prod)."
  type        = list(string)
  default     = []
}

variable "access_allowed_emails" {
  description = "Email addresses allowed through Access."
  type        = list(string)
  default     = []
}

variable "access_allowed_email_domains" {
  description = "Email domains allowed through Access."
  type        = list(string)
  default     = []
}

variable "access_session_duration" {
  description = "How long an Access session lasts."
  type        = string
  default     = "8h"
}

variable "name" {
  description = "Prefix of resource names, e.g. \"ap-staging\"."
  type        = string
}
