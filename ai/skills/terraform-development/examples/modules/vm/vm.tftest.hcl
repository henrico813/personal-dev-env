# Each run plans the module and makes nothing. The inputs below are the
# tests' own, so no test depends on a stack's terraform.tfvars.

variables {
  name         = "test"
  image_file   = "test.qcow2"
  network_cidr = "203.0.113.0/24"
  host_number  = 20
  ipv4_gateway = "203.0.113.1"
}

# A VM on a network that is not a /24 must get that network's prefix
# length. With a wrong one, the VM cannot reach hosts in the other half
# of its network.
run "ipv4_address_spans_whole_network_with_prefix" {
  command = plan

  variables {
    network_cidr = "198.51.100.0/23"
    host_number  = 300
  }

  assert {
    condition     = output.ipv4_address == "198.51.101.44/23"
    error_message = "Host 300 of 198.51.100.0/23 is 198.51.101.44/23, not ${output.ipv4_address}."
  }
}

# A stack gives memory in GiB and the VM resource takes MiB. Without the
# conversion, a 3 GiB VM would get 3 MiB and fail to boot.
run "memory_gb_reaches_vm_as_mib" {
  command = plan

  variables {
    memory_gb = 3
  }

  assert {
    condition     = terraform_data.vm.input.memory_mb == 3072
    error_message = "3 GiB is 3072 MiB, not ${terraform_data.vm.input.memory_mb}."
  }
}

# Host number 0 must stop the plan. Without the validation the plan
# passes, and the VM gets the network's own address, which no host
# can use.
run "host_number_rejects_network_address" {
  command = plan

  variables {
    host_number = 0
  }

  expect_failures = [var.host_number]
}
