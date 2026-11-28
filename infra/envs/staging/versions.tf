terraform {
  required_version = "1.10.10"

  required_providers {
    digitalocean = {
      source  = "digitalocean/digitalocean"
      version = "2.109.0"
    }
    cloudflare = {
      source  = "cloudflare/cloudflare"
      version = "5.28.1"
    }
  }

  # Remote state: not chosen yet (ADR 027 "Open items", infra/README.md "State backend": private, EU, encrypted,
  # locked, versioned). Placeholder only; nothing is configured.
  # backend "s3" {
  #   bucket = "<state bucket>"
  #   key    = "staging/terraform.tfstate"
  #   region = "<region>"
  # }
}

# Tokens come from the environment of whoever plans (DIGITALOCEAN_TOKEN, CLOUDFLARE_API_TOKEN), scoped to staging.
provider "digitalocean" {}

provider "cloudflare" {}
