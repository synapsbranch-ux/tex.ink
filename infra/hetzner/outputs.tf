output "ipv4" {
  description = "Point the TexInk domain and auth.<domain> here."
  value       = hcloud_server.texink.ipv4_address
}

output "ipv6" {
  value = hcloud_server.texink.ipv6_address
}
