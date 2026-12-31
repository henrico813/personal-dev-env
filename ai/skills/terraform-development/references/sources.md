# Sources

Each rule in SKILL.md comes from one of three published guides. This
file sums up what each guide says and quotes the lines the rules
rest on, so a reader can check a rule without opening the guide. The
quotes come from Terraform 1.17's docs and OpenTofu 1.13's. When a
guide and SKILL.md differ, follow SKILL.md, and tell the user about
the difference.

## Contents

- HashiCorp's Terraform style guide
- OpenTofu's docs
- Google Cloud's best practices for Terraform
- Which guide each rule comes from
- Rules with no guide behind them

## HashiCorp's Terraform style guide

<https://developer.hashicorp.com/terraform/language/style>

HashiCorp makes Terraform. Its style guide has two parts: how to
write the code, and how to run it as a team. OpenTofu has no style
guide of its own, and the rules below hold for OpenTofu too.

On layout and names:

- Run `terraform fmt` and `terraform validate` before each commit.
- "Use nouns for resource names and do not include the resource type
  in the name." Words are joined by underscores.
- "Include a type and description for every variable. Include a
  description for every output."
- "Avoid overuse of variables and local values."
- "Use `#` for single and multi-line comments."
- A folder has `main.tf` for resources, `variables.tf` and
  `outputs.tf`. The `terraform` block with `required_version` and
  `required_providers` goes in `terraform.tf`. Many repositories,
  and Google's guide, name that file `versions.tf`.

On variables:

- "When deciding whether to expose a variable for a resource
  setting, consider whether that parameter will change between
  deployments."
- "If the variable is optional, define a reasonable `default`."
- A sensitive variable gets `sensitive = true`. "Terraform will
  still store this value in plain text in its state".
- A `validation` block adds a rule to a variable's type. The guide
  says to use one "when your variable values have uniquely
  restrictive requirements".

On sharing code between environments, for teams that do not use
HashiCorp's hosted service:

> we recommend that you use modules to encapsulate your
> configuration, and use a directory for each environment so that
> each one has a separate state file. The configuration in each of
> these directories would call the local modules, each with
> parameters specific to their environment.

- "We recommend that you define child modules in the
  `./modules/<module_name>` directory."

On tests:

- "Write tests for your modules."
- "Tests differ from validation methods such as variable validation,
  preconditions, postconditions, and check blocks. These features
  focus on verifying the infrastructure deployed by your code, while
  tests validate the behavior and logic of your code itself."

On versions, state and secrets:

- "Pin your Terraform, provider, and module versions."
- Commit `.terraform.lock.hcl`. Do not commit `terraform.tfstate`
  or its backups, the `.terraform` folder, a saved plan, or a
  `.tfvars` file that holds sensitive values.
- "Since your state contains sensitive information, avoid sharing
  full state files when possible."
- Give provider credentials through environment variables or a
  secrets manager.

## OpenTofu's docs

<https://opentofu.org/docs/>

OpenTofu's docs describe the language, each function and each
command. They are the source for what `tofu` does, and for where it
differs from Terraform.

On modules, from "Creating Modules":

- "A good module should raise the level of abstraction by describing
  a new concept in your architecture".
- "We do not recommend writing modules that are just thin wrappers
  around single other resource types."
- A `moved` block records that a resource has a new address.
  OpenTofu then treats the object at the old address as the one at
  the new address, and plans no destroy.

On tests, from "Command: test":

- "By default, `tofu test` uses `tofu apply` to create real
  infrastructure." A `run` block with `command = plan` only plans.
- Variables reach a test in this order, and a later one wins:
  `TF_VAR_` environment variables, `terraform.tfvars` and
  `*.auto.tfvars` in the folder, the same files in the folder that
  holds the test files, `-var` and `-var-file`, the `variables`
  block of the test file, then the `variables` block of the `run`
  block.
- `expect_failures` lists the variables, resources or checks that a
  run expects to fail. It tests `validation` blocks and other
  conditions written in the code. It does not test errors a
  provider reports.
- A `mock_provider` block replaces a provider, so that no resource
  is made or read. OpenTofu makes up each computed value: `0` for a
  number, `false` for a bool, a random string for a string.
- `override_resource`, `override_data` and `override_module`
  replace one resource, data source or module call in the same way.

On functions:

- `cidrhost(prefix, hostnum)` "calculates a full host IP address for
  a given host number within a given IP network address prefix".
  `cidrhost("192.0.2.0/24", 16)` gives `192.0.2.16`.
- `cidrnetmask(prefix)` gives the mask of a network, and
  `cidrsubnet` gives a smaller network inside one.

On commands:

- `tofu validate` needs an initialized folder. `tofu init
  -backend=false` prepares one "without accessing any configured
  backend".
- With `tofu show -json`, "any sensitive values in OpenTofu state
  will be returned in plain text".
- `tofu state list` prints the address of each resource in the
  state.

On differences from Terraform:

- "Code in the OpenTofu language is stored in plain text files with
  the `.tf` or `.tofu` file extensions." When `foo.tf` and
  `foo.tofu` are in one folder, "OpenTofu will only load `foo.tofu`
  and ignore `foo.tf`". Test files follow the same rule, with
  `.tofutest.hcl` over `.tftest.hcl`.
- A `language` block with a `compatible_with` block states the
  OpenTofu versions a module works with. "Blocks of this type are
  accepted only in OpenTofu v1.12 and later."
- The docs call `required_version` in the `terraform` block "an
  alternative way to specify version constraints", for a module
  that must also work with older OpenTofu or with Terraform. "Older
  versions of OpenTofu interpreted this setting as specifying an
  OpenTofu version constraint in all cases".
- Tried on OpenTofu 1.13.9: with `required_version = "< 1.0"` in a
  `.tf` file, `tofu init` and `tofu validate` pass. With a rule
  that shuts 1.13.9 out in a `.tofu` file, or in a `language`
  block, `tofu init` fails with "Incompatible module".
- For a module that must run under both tools, the docs say to
  write OpenTofu's version rule in `versions.tofu` and Terraform's
  in `versions.tf`. "When both `versions.tofu` and `versions.tf`
  files are present, OpenTofu will ignore the `versions.tf` file".
  "At the time of writing this documentation Terraform does not
  read `.tofu` files".
- The `encryption` block is in OpenTofu's docs under "State and
  Plan Encryption". Terraform's reference for the `terraform` block
  names no such block.
- A provider's `source` with no host name, such as `hashicorp/http`,
  means `registry.opentofu.org/hashicorp/http`.

## Google Cloud's best practices for Terraform

<https://cloud.google.com/docs/terraform/best-practices/general-style-structure>

Google's guide has pages on style, root modules, reusable modules
and testing. Its examples are for Google Cloud, and the rules below
hold for any provider.

On variables, from "Use variables carefully":

- "Variables must have descriptions." "Give variables defined
  types."
- "For variables that have environment-specific values (such as
  `project_id`), don't provide default values. This way, the calling
  module must provide meaningful values."
- "Only parameterize values that must vary for each instance or
  environment." "If there's only a small chance that a variable
  might be needed, don't expose it."
- A number's name holds its unit, "such as `ram_size_gb`".

On outputs, from "Expose outputs":

- "Don't pass outputs directly through input variables, because
  doing so prevents them from being properly added to the dependency
  graph." An output's value names a resource's attribute.

On shared code, from the page on root modules:

- A service has a `modules` folder with its real configuration and
  an `environments` folder with one root configuration for each
  environment.
- "To share code across environments, reference modules." "In
  service modules, hard-code common inputs and only require
  environment-specific inputs as variables."
- "In root modules, declare each provider and pin to a minor
  version."
- "For root modules, provide variables by using a `.tfvars`
  variables file." The guide says not to use `-var` flags:
  "Command-line options are ephemeral and easy to forget."

On reusable modules:

- "Shared modules must not configure providers or backends." A
  shared module sets the lowest provider version it needs, with
  `>=`.
- "Terraform doesn't track refactored resources." "use `moved`
  blocks when refactoring."

On testing:

- "The best approach is to break up your architecture into modules
  and test those individually."
- Use the cheapest method first: static checks such as `terraform
  validate`, then tests of one module, then tests of a whole
  environment.

On count and `for_each`:

- "Use count for conditional values" and "Use for_each for iterated
  resources".

## Which guide each rule comes from

| Section of SKILL.md | HashiCorp | OpenTofu | Google |
| --- | --- | --- | --- |
| Share a module between stacks | Multiple environments; Local modules | Creating Modules; `moved` | Root modules; Reusable modules |
| Test what the code works out | Integration and unit testing | Command: test | Testing |
| Take network values as inputs | Variables | `cidrhost`, `cidrnetmask` | Use variables carefully |
| Write variables, outputs and names | Code style; Variables; Outputs | | Use variables carefully; Expose outputs |
| Pin versions and protect state | Version pinning; .gitignore; Secrets management | Language and Compatibility Settings; Command: show | Pin to minor provider versions |
| Where the two tools differ | | Files and Directories; Language and Compatibility Settings | |
| Check a change | Code formatting; Code validation | Command: validate | Use less expensive test methods first |

## Rules with no guide behind them

These rules follow from the guides and are not written in any of
them. Change one when it proves wrong in use.

- An assert must not compare a variable with the value its
  `terraform.tfvars` gives it. The guides say tests check logic, and
  `behavior-focused-testing` says a test must be able to catch a
  bug. No guide names this case.
- A test's inputs differ from the real settings. This follows from
  the order in which `tofu test` loads variables.
- A network value is never written inside an expression. The guides
  say which values are variables, and name no network value.
- Examples use the documentation address ranges. Those ranges are
  set aside in RFC 5737 and RFC 3849, and `example.com` in
  RFC 2606.
- An agent runs no command that changes state unless the user asked
  for it.
