variable "name" {
  description = "Name of the machine and its resources."
  type        = string
  default     = "texink"
}

variable "server_type" {
  description = "Machine size. Compiles are CPU-bound: 8 vCPU handles a few hundred active writers."
  type        = string
  default     = "ccx33"
}

variable "location" {
  description = "Hetzner location, for example fsn1, nbg1, hel1 or ash."
  type        = string
  default     = "fsn1"
}

variable "volume_gb" {
  description = "Size of the data volume in GB."
  type        = number
  default     = 200
}

variable "ssh_public_key" {
  description = "Public key allowed to sign in as root."
  type        = string
}

variable "ssh_allowed_ips" {
  description = "Addresses allowed to reach SSH."
  type        = list(string)
  default     = ["0.0.0.0/0", "::/0"]
}

variable "repository" {
  description = "Git repository holding deploy/compose. For a private repository, put a read-only token in the URL."
  type        = string
  default     = "https://github.com/synapsbranch-ux/tex.ink.git"
}

variable "revision" {
  description = "Branch or tag to deploy."
  type        = string
  default     = "main"
}
