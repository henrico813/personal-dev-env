---
name: terraform-development
description: >-
  Plans, writes, refactors, tests and reviews Terraform and OpenTofu
  code: `.tf`, `.tofu`, `.tfvars` and `.tftest.hcl` files. Covers one
  shared module for stacks that repeat the same resources, tests that
  check what the code works out and not the settings it was given,
  network values that come in as inputs, variables and outputs, pinned
  versions, state and secrets. Marks what holds for only one of the
  two tools. Use when planning changes to, changing or reviewing such
  files, and before adding a new stack that is like one already in
  the repository. Not for running a command with no change to the
  code, such as `tofu validate`, `tofu plan` or an apply the user
  asked for, and not for unrelated work in a repository that happens
  to contain Terraform code. A script that wraps `tofu` belongs to its
  own language's skill, such as python-development.
metadata:
  scope: personal
---

# Terraform Development

Terraform and OpenTofu code describes machines and networks that
already run. A wrong change here can delete a machine, and a test
that checks nothing lets it through. The rules below come from three
published guides: HashiCorp's Terraform style guide, OpenTofu's docs,
and Google Cloud's best practices for Terraform.
[references/sources.md](references/sources.md) sums up each guide and
says which rule comes from which. A rule that the repository's own
`AGENTS.md` or docs set wins over this skill.

OpenTofu is the open-source fork of Terraform. Both read the same
`.tf` files. This skill writes each command as `tofu`. With
Terraform, type `terraform` in its place, and read "Where the two
tools differ" first.

## Inputs

- The `.tf` files to plan, write or review, and each module they
  call.
- The repository's `AGENTS.md` and README, for how it runs `tofu`,
  such as a wrapper script, and where its secrets come from.
- The tool and its version: `tofu version`, and the version rule in
  the code, a `language` block or `required_version`.
- For a review, the diff and the commit it starts from.

## Terms

- A root module is a folder where `tofu` runs. It has its own
  state, the record of what `tofu` has made. This skill calls a
  root module a stack, as many repositories do. A stack may hold one
  environment, such as production, or one machine. The word does not
  mean Terraform's own Stacks feature.
- A child module is a folder of `.tf` files that a stack calls
  through a `module` block. A shared module is a child module that
  two or more stacks call.
- An input variable is a `variable` block. A stack gets its values
  from `terraform.tfvars`, and a child module from the `module`
  block that calls it.
- A provider is the plugin that talks to one service, such as a
  cloud or a hypervisor. `required_providers` lists the providers a
  folder needs. A backend is the place where a stack keeps its
  state.
- A test file, `<name>.tftest.hcl`, holds `run` blocks. Each `run`
  plans or applies the code, and its `assert` blocks check the
  result.

## Workflow

1. Read every `.tf` file of each stack you change, each module it
   calls, and its test files. A stack is one document: the split
   into files changes nothing.
2. List the other stacks in the repository: the folders that hold
   a `provider` or `backend` block. Compare them with yours, as
   "Share a module between stacks" says.
   - When the task asks for a new stack like one that already runs,
     do not write the new stack as a copy. Follow "Share a module
     between stacks": move the running stack's resources into
     `modules/<name>`, add `moved` blocks to the running stack, and
     make the new stack call the same module. Name the stack's
     `module` block like the folder, such as `module "vm"` for
     `modules/vm`. Your answer then changes the running stack too.
   - Give that answer in two steps, one commit each, with each file
     in full. Step one is the move. It holds the module (`main.tf`,
     `variables.tf`, `outputs.tf`, `versions.tf` and a new test file,
     as in the examples), and the running stack with a `module` block
     in place of its resource blocks, a `moved` block for each
     resource, and any outputs taken from the module. Each value that
     differs between the stacks is a module input, and the running
     stack's `module` block passes its current value, so its plan
     shows 0 to add, 0 to change, 0 to destroy. Step two is the new
     stack: its own `provider`, backend with its own state,
     `versions.tf` and `terraform.tfvars`, and a `module` block with
     `source = "../../modules/<name>"`. It has no `moved` block, since
     it never held the resources.
3. Load `self-documenting-code` for comments, and
   `behavior-focused-testing` before you write or review a test.
4. Make the change by the rules below.
   [examples/README.md](examples/README.md) shows two stacks that
   share one module, with tests. Read it before you write a shared
   module or a test file.
5. Check the change as "Check a change" says, and report as Output
   format says.

## Share a module between stacks

Two stacks that hold the same resource blocks drift apart. A fix made
in one copy is missing in the other, and nobody can tell whether a
difference between them is meant.

- When two or more stacks hold the same resource blocks, move those
  blocks into one module under `modules/<name>`. Each stack then
  calls the module. HashiCorp's style guide and Google's guide both
  give this layout: one folder per environment, each calling shared
  local modules.
- Before you copy a stack to make a new one, look for the lines
  that would differ. Each one becomes an input variable of the
  shared module, such as the file name of a disk image.
- A value that is the same in every stack stays a literal in the
  module. Google's guide says to hard-code common inputs and to take
  only what differs as variables. A network value is the exception,
  as "Take network values as inputs" says.
- Each stack keeps what is its own: its `provider` blocks, its
  backend, its `required_providers` versions, its `terraform.tfvars`
  and the `module` block with its own values. A shared module
  configures no provider and no backend, as Google's guide says. It
  only names the providers it needs in `required_providers`.
- A stack's output takes its value from the module, as in
  `value = module.vm.ipv4_address`. An output's value comes from a
  resource, never straight from an input variable, so that `tofu`
  sees what it depends on.
- Write no module for one stack, and none that only wraps one
  resource and passes each argument through. OpenTofu's docs call
  that needless: use the resource in the stack.

Moving a resource into a module changes its address, the name
`tofu` knows it by. Without help, `tofu` plans to destroy the old
address and create the new one. A `moved` block in the stack tells
it that both are the same object:

```hcl
moved {
  from = example_vm.main
  to   = module.vm.example_vm.main
}
```

`from` is the resource's old address in the stack. `to` is the word
`module`, the name of the stack's `module` block, and then the
resource's type and name as the module writes them.

- Add one `moved` block for each resource you move, in each stack
  that already holds the resource. Keep the resource's name inside
  the module, so `to` differs from `from` only by the `module.<name>.`
  prefix.
- Make the move its own commit, with no other change. Its plan must
  then show nothing to add, change or destroy, as in
  `Plan: 0 to add, 0 to change, 0 to destroy.` When you may not run
  a plan, say so in your report and leave that check to the user.
- When the task also adds a stack, make the move first. Add the new
  stack in a later commit, so the move's plan stays empty.
- A plan that destroys or replaces a moved resource is a problem.
  Stop and report it. Never apply it.

## Test what the code works out

Follow `behavior-focused-testing` for which tests are worth
keeping. These rules add how that looks in a `.tftest.hcl` file.
HashiCorp's style guide says tests check "the behavior and logic of
your code itself".

- Assert on a value the code works out: an address built from
  parts, a unit it converts, a resource that exists only when a
  flag is set, a `validation` that refuses bad input.
- Never assert that an input variable has the value its
  `terraform.tfvars` gives it, as `var.user == "admin"` does. Never
  assert that an argument has the literal written on the same
  resource. Such a test repeats the settings. It passes when the
  code is wrong, and fails only when someone changes a setting on
  purpose.
- Before you keep an assert, ask which wrong line in the `.tf`
  files would make it fail. When no line would, delete it.
- Give each test its own inputs, in a `variables` block of the test
  file or of one `run` block. `tofu test` also loads the
  `terraform.tfvars` of the folder it runs in, and the test file's
  values win. A test that leans on `terraform.tfvars` breaks when a
  real setting changes.
- Pick test inputs that differ from the real settings and from the
  defaults. A test of an address on a `/23` network finds a `/24`
  that the code wrote by hand. A test on a `/24` network does not.
- Test a shared module in its own folder, in
  `modules/<name>/<name>.tftest.hcl`. A stack that only calls a
  module with literals holds no logic and needs no test file.
- Write `command = plan` in each `run` block. The default,
  `apply`, makes real machines. Replace a provider that needs
  credentials with a `mock_provider` block. A mocked provider makes
  up each value the real one would work out, so assert only on
  values your own code sets.
- Test a `validation` block with `expect_failures` when a wrong
  value would otherwise plan with no error. Host number 0 is such a
  value, since the address worked out from it is the network's own:

  ```hcl
  run "host_number_rejects_network_address" {
    command = plan

    variables {
      host_number = 0
    }

    expect_failures = [var.host_number]
  }
  ```

  Write no test for a validation that only rewords an error the plan
  would give anyway.
- Give each `run` block the short doc that `self-documenting-code` asks
  of every test, as a `#` comment above it.
- Name each `run` block as `behavior-focused-testing` names a test,
  without the `test_` prefix, which `tofu` does not need.

## Take network values as inputs

A value that belongs to the network, and not to the code, comes in
as an input variable. Such values are an address, a prefix length, a
gateway, a DNS server, a VLAN number, a bridge name and a domain
name. HashiCorp's style guide says to make a variable of a value
that changes between deployments, and a network is such a value.
This holds even when every stack gives the same value, since a
network can change while the code stays the same.

- Never write a network value into an expression, as the `/24` in
  `"${var.address}/24"`. The code then holds half of the fact. When
  the network grows to a `/23`, each stack still plans without an
  error, and each machine gets the wrong prefix.
- State each network once in a stack, as an address with its prefix
  length, such as `network_cidr = "192.0.2.0/24"`. Work the rest
  out from it in a `locals` block, which names values worked out
  from others:

  ```hcl
  locals {
    prefix_length = split("/", var.network_cidr)[1]
    ipv4_address  = "${cidrhost(var.network_cidr, var.host_number)}/${local.prefix_length}"
  }
  ```

  `cidrhost` gives the address of one host in a network, and
  `cidrnetmask` gives the network's mask.
- Give a network variable no default in a shared module. Google's
  guide says a value that differs per environment gets none, so
  that each stack must state it.
- Keep a stack's network values in its `terraform.tfvars`, never in
  a `-var` flag, which nobody can review later.
- Check a network variable in a `validation` block, so a wrong
  value stops the plan with your message:

  ```hcl
  validation {
    condition     = can(cidrhost(var.network_cidr, 0))
    error_message = "Give network_cidr as an address and prefix length, such as 192.0.2.0/24."
  }
  ```

- Make no variable for a value of the code that is the same
  everywhere, such as a machine type. HashiCorp's guide says to
  avoid overuse of variables, and Google's says to take only the
  values that must vary.
- In examples, docs and tests, use the address ranges kept for
  documentation: `192.0.2.0/24`, `198.51.100.0/24`, `203.0.113.0/24`
  and `2001:db8::/32`, with `example.com` for names. Never copy a
  real address into them.

## Write variables, outputs and names

These rules are from HashiCorp's style guide. The rules on units
and on `for_each` are from Google's guide.

- Give each variable a `type` and a `description`, and each output
  a `description`.
- Give a variable a default only when a caller may leave it out.
- Mark a secret variable `sensitive = true`. This hides it in the
  output of `tofu`, and still stores it in the state.
- Name each resource, variable and output with a noun, in lowercase
  words joined by underscores. Leave the resource type out of a
  resource's name: `"example_vm" "web"`, not `"example_vm" "web_vm"`.
- Put the unit in the name of a number, such as `memory_gb` and
  `disk_size_gb`.
- Keep the file names the repository uses. In a new folder, use
  `main.tf`, `variables.tf`, `outputs.tf` and `versions.tf`.
- Use `for_each` for resources that each have a name, and `count`
  to switch one resource on or off.
- Write comments with `#`.

## Pin versions and protect state

- State the OpenTofu versions the code works with in a `language`
  block:

  ```hcl
  language {
    compatible_with {
      opentofu = ">= 1.12"
    }
  }
  ```

  The block needs OpenTofu 1.12 or later. OpenTofu 1.13 takes a
  `required_version` line in a `.tf` file as Terraform's version
  rule and does not check it. So such a line stops nothing, even
  when it shuts out the OpenTofu version that runs.
- Give each provider in `required_providers` a `source` and a
  `version`. A stack pins a provider to a minor version, such as
  `~> 4.2.0`. A shared module sets only a lowest version, such as
  `>= 4.2`.
- Commit `.terraform.lock.hcl`, which records the exact provider
  versions.
- Never commit a state file, such as `terraform.tfstate` and its
  backups, the `.terraform` folder, a saved plan, or a `.tfvars`
  file that holds a secret.
- State holds each secret in plain text, unless the stack encrypts
  it. Never print a state file or a saved plan, and never run
  `tofu state pull` or `tofu show -json`. Plain `tofu show` and
  `tofu state show` print the state too, and hide only the values
  marked sensitive. To learn which resources a stack has, run
  `tofu state list`, which prints only addresses. Like `tofu plan`,
  it reads the real state and needs the stack's credentials.
- Take a secret from an environment variable or a secrets manager,
  never from a literal in a `.tf` file.

## Where the two tools differ

Check the other tool's docs before you use a feature that only one
tool's docs describe. These differences are in OpenTofu's docs:

- OpenTofu also reads `.tofu` files. When `main.tf` and `main.tofu`
  are in one folder, it loads only `main.tofu`. OpenTofu does the
  same with `.tofutest.hcl` and `.tftest.hcl` test files. Terraform
  reads no `.tofu` file.
- Terraform does not know the `language` block. It states its
  versions with `required_version` in the `terraform` block.
- A module for both tools states OpenTofu's versions in
  `versions.tofu` and Terraform's in `versions.tf`. The two tools
  number their versions apart, so one line cannot be right for
  both. OpenTofu then skips `versions.tf`, so write
  `required_providers` in both files.
- The `encryption` block, which encrypts state and saved plans, is
  OpenTofu's. Do not remove it to make a stack run under Terraform.
- OpenTofu gets providers and modules from its own registry,
  `registry.opentofu.org`. A `source` such as `hashicorp/aws` works
  in both tools.

## Check a change

Run these in each folder you changed, and in each stack that calls
a module you changed, cheapest first, as Google's guide says:

```bash
tofu fmt -check -recursive
tofu init -backend=false
tofu validate
tofu test
```

- `tofu fmt` needs no setup. Run it without `-check` to fix the
  layout it reports.
- `tofu validate` and `tofu test` need `tofu init`. With
  `-backend=false` it downloads providers and modules, and reads no
  state.
- Before `tofu test`, read each `run` block of the test files. A
  run with no `command = plan` applies. When its provider is not
  mocked, do not run the tests, and report the run. A run that only
  plans makes nothing. With a provider that is not mocked, it still
  needs that provider's credentials, and fails without them.
- `tofu plan` reads the real state and needs the stack's
  credentials. Run it when the repository's instructions or the user
  say you may. Read its `Plan:` line, such as `Plan: 1 to add, 0 to
  change, 0 to destroy`, and each resource marked as replaced.
  Report a destroy or a replace that the task did not ask for, and
  never apply it.
- Run `tflint`, a linter for Terraform code, too when the
  repository has a `.tflint.hcl` file.

## Review a change

Load `review-plan` for the review itself, and report in its layout.
For each changed folder, report as a required correction:

- resource blocks that another stack also holds, with the module
  that would hold them
- an assert that repeats a setting, with the worked-out value it
  could check in its place
- a network value written in an expression or as a default of a
  shared module
- a variable with no type or description, or a provider with no
  version
- a moved resource with no `moved` block
- a state file, a saved plan or a secret in the diff

## Output format

For a change, report:

- each check you ran with its result, such as "`tofu test`: 3
  passed", and each check you did not run, with why
- whether a plan ran, and its counts of resources to add, change
  and destroy
- each `moved` block you added
- when you could not run a plan, that the user must run it before
  any apply

For a review, each finding keeps `review-plan`'s line. Its problem
names the rule the code breaks.

## Guardrails

- Never run `tofu apply`, `tofu destroy` or `tofu import`, and no
  `tofu state` command that changes state, such as `mv`, `rm` and
  `push`. Run one only when the user asked for that command in this
  task. Each one changes real machines or their record, and is hard
  to undo.
- Never delete a state file, a state backup or
  `.terraform.lock.hcl`.
- Never weaken a test or delete a `moved` block to make a check
  pass.
- Keep real machine details out of examples, tests and comments, as
  the privacy review in the `pull-request` skill says.

## When a tool is missing

- If `tofu` is not installed and `terraform` is, look for a
  `language` block, an `encryption` block and a `.tofu` file. Code
  that follows this skill has a `language` block. When the code has
  one of the three, run only `terraform fmt -check -recursive`.
  Terraform stops with an error on both blocks, in `init` too, and
  skips each `.tofu` file. Say that `validate` and `test` did not
  run, and that no `.tofu` file was checked. When the code has none
  of them, run all four checks with `terraform`. Say which tool ran.
- If neither is installed, say that no check ran, and mark the
  change as not validated.
- If `tofu init` cannot reach the registry, run `tofu fmt`, and say
  that `tofu validate` and `tofu test` did not run.

## Final checks

- No two stacks hold the same resource blocks, or your report names
  the copies you left and why.
- Each moved resource has a `moved` block, and its plan shows no
  destroy, or your report says no plan ran.
- Each assert would fail for some wrong line in the `.tf` files,
  and none compares a variable with its `terraform.tfvars` value.
- Each test sets its own inputs and has `command = plan`.
- No network value is written in an expression, and no network
  variable of a shared module has a default.
- Examples and tests use only documentation addresses.
- Each variable has a type and a description, and each provider a
  version.
- Each folder states its tool versions in a `language` block, or in
  `required_version` under Terraform.
- You ran no command that changes state, and printed no state.
- Your report lists the checks that ran and those that did not.

## References

- [references/sources.md](references/sources.md): read when a rule
  above is unclear, or when you need the guide a rule comes from.
- [examples/README.md](examples/README.md): read before you write a
  shared module or a test file.
- [references/evaluation.md](references/evaluation.md): read only
  when testing or revising this skill.

## Remembering corrections

When the user corrects how you plan, write, test or review
Terraform or OpenTofu code, follow
[skill-fix](../skill-fix/SKILL.md) with the skill name
`terraform-development`, and offer once to fix the skill's text.
