// Refuses a shell call that deletes many sessions' scratch folders at once,
// such as `rm -rf ~/.local/state/pde-work.*`, before OpenCode runs it.
// The rules are regent/command-rules.js, which chezmoi installs beside plugins/
// so OpenCode does not load it as a plugin.

// A broken rules file must not stop every shell call, so the guard is then off.
async function loadRule() {
  try {
    const { findScratchDelete } = await import("../pde-command-rules.js");
    if (typeof findScratchDelete === "function") return findScratchDelete;
    console.error("pde.scratch-delete-guard: pde-command-rules.js has no findScratchDelete; scratch deletes are not refused");
  } catch (error) {
    console.error(`pde.scratch-delete-guard: cannot load pde-command-rules.js; scratch deletes are not refused: ${error}`);
  }
  return () => null;
}

export default {
  id: "pde.scratch-delete-guard",
  async setup(ctx) {
    const findScratchDelete = await loadRule();
    await ctx.tool.hook("execute.before", (event) => {
      const command = event.input?.command;
      if (event.tool !== "shell" || typeof command !== "string") return;
      // OpenCode fails the call with this message, and the shell never starts.
      const refusal = findScratchDelete(command);
      if (refusal !== null) throw new Error(refusal);
    });
  },
};
