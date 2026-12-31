# The stack of the database VM. It keeps its own state, and gives the
# shared module only the values that differ from the other stack.

module "vm" {
  source = "../../modules/vm"

  name         = "db"
  image_file   = "db.qcow2"
  network_cidr = var.network_cidr
  host_number  = 11
  ipv4_gateway = var.ipv4_gateway
}
