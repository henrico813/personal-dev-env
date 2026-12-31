# Example: two stacks that share one module

Two stacks, `web` and `db`, each make one virtual machine. The
machines differ in four values. Everything else is in one shared
module, which has the tests.

```text
modules/vm/           the shared module
  main.tf             the VM, and how its address is worked out
  variables.tf        what a stack must give, and two validations
  outputs.tf
  versions.tf
  vm.tftest.hcl       three tests of what the module works out or refuses
stacks/web/           one stack, with its own state
  main.tf             the module call, with this stack's values
  variables.tf        the network values the stack takes
  terraform.tfvars    the network values themselves
  outputs.tf
  versions.tf
stacks/db/            the same files, with other values
```

`terraform_data` stands in for a provider's VM resource. It is built
into `tofu`, so the example runs with no provider download and no
credentials. A real module has the provider's resource in its place,
and each stack has a `provider` block and `required_providers`. The
module also lists the provider in `required_providers`, with a
lowest version such as `>= 4.2`.

Each `versions.tf` holds a `language` block, so the example needs
OpenTofu 1.12 or later. Terraform does not know that block and
reports an error.

## What to read

1. `stacks/web/main.tf` and `stacks/db/main.tf`. Each holds only a
   `module` block. Compare the two to see every value in which the
   machines differ. Both are on one network. Its values are still
   inputs, since a network can change while the code stays the
   same.
2. `modules/vm/main.tf`. The address comes from `network_cidr` and
   `host_number`. No prefix length is written in the code. The
   machine type is the same for every VM, so it is a literal and
   not a variable.
3. `modules/vm/vm.tftest.hcl`. Each test sets its own inputs. Two
   check a value that `main.tf` works out, and one checks an input
   the module refuses. The address test uses a `/23` network, so it
   fails when someone writes `/24` into the code. The validation of
   `network_cidr` has no test: without it the plan still stops, with
   a less clear error.

## What the example replaces

Without the module, each stack holds the whole resource block, and
the second stack starts as a copy of the first:

```hcl
resource "terraform_data" "vm" {
  input = {
    name         = "db"
    image_file   = "db.qcow2"
    ipv4_address = "${var.ipv4_address}/24"
    memory_mb    = 2048
    machine      = "q35"
  }
}
```

Neither stack of the example existed before, so neither has a
`moved` block. A stack that already holds this resource gets one
when the resource moves into the module. Its `to` names the resource
as the module writes it, `module.vm.terraform_data.vm`.

The copied stack's test file then repeats the settings, and passes
whatever the code does:

```hcl
assert {
  condition     = var.ipv4_address == "192.0.2.11"
  error_message = "The db stack should use its planned address."
}
```

## Check the example

Copy the `examples` folder to a scratch folder and run this in the
copy, so that the folders `tofu init` makes stay out of the skill:

```bash
tofu fmt -check -recursive
for folder in modules/vm stacks/web stacks/db; do
  (cd "$folder" && tofu init -backend=false && tofu validate)
done
(cd modules/vm && tofu test)
```

`tofu test` ends with `Success! 3 passed, 0 failed.`
