// Replaces secret values in every finished tool result before OpenCode saves
// it or sends it to the model, so `cat .env` or `docker inspect` cannot leak.
// The rules are regent/secret-rules.js, which chezmoi installs beside plugins/
// so OpenCode does not load it as a plugin.
import { maskValue } from "../pde-secret-rules.js";

export default {
  id: "pde.secret-redaction",
  async setup(ctx) {
    await ctx.tool.hook("execute.after", (event) => {
      // OpenCode error events carry no command output; see tool.ts lines 131-149.
      if (event.status === "completed") event.result = maskValue(event.result);
    });
  },
};
