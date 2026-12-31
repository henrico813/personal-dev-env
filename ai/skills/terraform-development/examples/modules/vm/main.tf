# Describes one virtual machine with a fixed address on a network.
# Each stack under stacks/ calls this module once.
#
# terraform_data stands in for a provider's VM resource, so the example
# plans and tests with no provider download and no credentials.

locals {
  prefix_length = split("/", var.network_cidr)[1]
  ipv4_address  = "${cidrhost(var.network_cidr, var.host_number)}/${local.prefix_length}"
}

resource "terraform_data" "vm" {
  input = {
    name         = var.name
    image_file   = var.image_file
    ipv4_address = local.ipv4_address
    ipv4_gateway = var.ipv4_gateway
    memory_mb    = var.memory_gb * 1024

    # Every VM uses this machine type, so it is no variable.
    machine = "q35"
  }
}
