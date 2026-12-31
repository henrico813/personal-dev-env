variable "host_number" {
  type        = number
  description = "Number of the VM's address within network_cidr, such as 10 for 192.0.2.10."

  validation {
    condition     = var.host_number > 0
    error_message = "Give host_number as 1 or more. Host 0 is the network's own address."
  }
}

variable "image_file" {
  type        = string
  description = "File name of the disk image the VM boots from."
}

variable "ipv4_gateway" {
  type        = string
  description = "IPv4 address of the network's gateway."
}

variable "memory_gb" {
  type        = number
  description = "Memory of the VM in GiB."
  default     = 2
}

variable "name" {
  type        = string
  description = "Name of the VM."
}

variable "network_cidr" {
  type        = string
  description = "Network the VM is on, as an address and prefix length, such as 192.0.2.0/24."

  validation {
    condition     = can(cidrhost(var.network_cidr, 0))
    error_message = "Give network_cidr as an address and prefix length, such as 192.0.2.0/24."
  }
}
