# The stack of the web server VM. It keeps its own state, and gives the
# shared module only the values that differ from the other stack.

module "vm" {
  source = "../../modules/vm"

  name         = "web"
  image_file   = "web.qcow2"
  network_cidr = var.network_cidr
  host_number  = 10
  ipv4_gateway = var.ipv4_gateway
  memory_gb    = 4
}
