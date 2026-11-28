# staging. Sizes follow the cost table of ADR 027; change them here, not in the modules.

variable "image_tag" {
  description = "The promoted image tag."
  type        = string
}

variable "registry_name" {
  description = "Name of the account's container registry."
  type        = string
}

variable "create_registry" {
  description = "Only one environment creates the account's registry."
  type        = bool
  default     = false
}

variable "api_instance_count" {
  type    = number
  default = 2
}

variable "api_instance_size" {
  type    = string
  default = "apps-s-1vcpu-0.5gb"
}

variable "worker_instance_size" {
  type    = string
  default = "apps-s-1vcpu-0.5gb"
}

variable "db_size" {
  type    = string
  default = "db-s-1vcpu-1gb"
}

variable "db_node_count" {
  description = "2 = primary and standby (staging has prod's shape, ADR 027 point 7)."
  type        = number
  default     = 2
}

variable "hostname" {
  description = "Public hostname of the api for staging."
  type        = string
}

variable "access_whole_host" {
  description = "Put the whole hostname behind Cloudflare Access with MFA (non-prod, ADR 027)."
  type        = bool
  default     = true
}

variable "access_hostnames" {
  description = "Further hostnames behind Cloudflare Access with MFA (e.g. admin consoles in prod)."
  type        = list(string)
  default     = []
}

variable "access_allowed_emails" {
  type    = list(string)
  default = []
}

variable "access_allowed_email_domains" {
  type    = list(string)
  default = []
}

variable "cloudflare_account_id" {
  type = string
}

variable "cloudflare_zone_id" {
  type = string
}

variable "origin_secret_env_name" {
  description = "Name of the api's environment variable holding the origin header value (declared in config/env.yaml once the app reads it); infra/envs/zone sets the header itself."
  type        = string
  default     = "ORIGIN_SECRET"
}

variable "env" {
  description = "Plain environment variables of every role."
  type        = map(string)
  default     = {}
}

# --- secrets: set outside git (TF_VAR_*), never in a tfvars file in the repo ---

variable "origin_header_value" {
  description = "This environment's origin header value, the same one infra/envs/zone sets for this hostname."
  type        = string
  sensitive   = true
}

variable "app_database_url" {
  description = "DATABASE_URL of the restricted app role, through the pool, sslmode=verify-full."
  type        = string
  sensitive   = true
}

variable "owner_database_url" {
  description = "DATABASE_URL of the owner role, for the migrate job only."
  type        = string
  sensitive   = true
}
