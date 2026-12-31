output "ipv4_address" {
  description = "Address of the VM with its prefix length, such as 192.0.2.10/24."
  value       = terraform_data.vm.input.ipv4_address
}

output "name" {
  description = "Name of the VM."
  value       = terraform_data.vm.input.name
}
