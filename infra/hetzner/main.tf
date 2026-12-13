# One Hetzner Cloud machine running deploy/compose: Caddy, the TexInk server,
# compile workers, PostgreSQL and Zitadel, with PostgreSQL and files on an
# attached volume. Backups go to a separate bucket (see docs/deploy.md).
#
#   cd infra/hetzner
#   export HCLOUD_TOKEN=...
#   terraform init && terraform apply -var 'domain=tex.example.org' ...
#
# Then point DNS for the domain and auth.<domain> at the printed address and
# finish the setup over SSH (docs/deploy.md, "One machine").

terraform {
  required_version = ">= 1.6"
  required_providers {
    hcloud = {
      source  = "hetznercloud/hcloud"
      version = "~> 1.52"
    }
  }
}

provider "hcloud" {}

resource "hcloud_ssh_key" "admin" {
  name       = "${var.name}-admin"
  public_key = var.ssh_public_key
}

resource "hcloud_firewall" "texink" {
  name = var.name

  rule {
    direction  = "in"
    protocol   = "tcp"
    port       = "22"
    source_ips = var.ssh_allowed_ips
  }
  rule {
    direction  = "in"
    protocol   = "tcp"
    port       = "80"
    source_ips = ["0.0.0.0/0", "::/0"]
  }
  rule {
    direction  = "in"
    protocol   = "tcp"
    port       = "443"
    source_ips = ["0.0.0.0/0", "::/0"]
  }
  rule {
    direction  = "in"
    protocol   = "udp"
    port       = "443"
    source_ips = ["0.0.0.0/0", "::/0"]
  }
}

resource "hcloud_server" "texink" {
  name         = var.name
  image        = "ubuntu-24.04"
  server_type  = var.server_type
  location     = var.location
  ssh_keys     = [hcloud_ssh_key.admin.id]
  firewall_ids = [hcloud_firewall.texink.id]
  user_data = templatefile("${path.module}/cloud-init.yaml", {
    repository = var.repository
    revision   = var.revision
  })

  public_net {
    ipv4_enabled = true
    ipv6_enabled = true
  }
}

# Docker's data (PostgreSQL, files, caches) lives here, so the machine can be
# rebuilt without losing it.
resource "hcloud_volume" "data" {
  name      = "${var.name}-data"
  size      = var.volume_gb
  server_id = hcloud_server.texink.id
  automount = true
  format    = "ext4"
}
