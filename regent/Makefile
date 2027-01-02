.PHONY: check

# The tests import .ts files, so they need a Node that runs
# TypeScript, such as the version in .node-version. Node 24 fails
# when given the folder alone, so this target passes the test files.
check:
	node --test '*.test.mjs'
