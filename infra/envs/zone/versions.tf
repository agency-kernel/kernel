terraform {
  required_version = "1.10.10"

  required_providers {
    cloudflare = {
      source  = "cloudflare/cloudflare"
      version = "5.28.1"
    }
  }

  # Remote state: not chosen yet (ADR 027 "Open items", infra/README.md "State backend": private, EU, encrypted,
  # locked, versioned). Placeholder only; nothing is configured.
  # backend "s3" {
  #   bucket = "<state bucket>"
  #   key    = "zone/terraform.tfstate"
  #   region = "<region>"
  # }
}

# The zone token comes from the environment of whoever plans (CLOUDFLARE_API_TOKEN): Zone WAF, Transform Rules, Zone
# Read on this zone only (infra/README.md "Provider tokens").
provider "cloudflare" {}
