variable "ipv4_gateway" {
  type        = string
  description = "IPv4 address of the network's gateway."
}

variable "network_cidr" {
  type        = string
  description = "Network the VM is on, as an address and prefix length, such as 192.0.2.0/24."
}
