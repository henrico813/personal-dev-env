// Replaces secret values in every finished tool result before OpenCode saves
// it or sends it to the model, so `cat .env` or `docker inspect` cannot leak.
// The rules are regent/secret-rules.js, which chezmoi installs beside plugins/
// so OpenCode does not load it as a plugin.

const WITHHELD =
  "[tool output withheld: ~/.config/opencode/pde-secret-rules.js is missing or broken; run pde-installer install]";

// OpenCode reads these fields, such as `content[].type: "text"`, to decide how
// to store a result; withholding them makes it report "Tool result missing".
// Only short one-word values, such as "completed" or "image/png", are kept.
const KEPT_KEYS = new Set(["type", "status", "mimeType"]);
const KEPT_VALUE = /^[\w./+-]{1,32}$/;

function isKeptField(key, value) {
  return KEPT_KEYS.has(key) && typeof value === "string" && KEPT_VALUE.test(value);
}

// Swaps every other string in a tool result for the WITHHELD notice.
function withholdValue(value) {
  if (typeof value === "string") return WITHHELD;
  if (Array.isArray(value)) return value.map(withholdValue);
  if (value !== null && typeof value === "object") {
    return Object.fromEntries(
      Object.entries(value).map(([key, item]) => [key, isKeptField(key, item) ? item : withholdValue(item)]),
    );
  }
  return value;
}

// Without working rules nothing can be masked, so every result is withheld
// rather than passed through.
async function loadMasker() {
  try {
    const { maskValue } = await import("../pde-secret-rules.js");
    if (typeof maskValue === "function") return maskValue;
    console.error("pde.secret-redaction: pde-secret-rules.js has no maskValue; withholding all tool output");
  } catch (error) {
    console.error(`pde.secret-redaction: cannot load pde-secret-rules.js; withholding all tool output: ${error}`);
  }
  return withholdValue;
}

// A rules bug that throws must not let the raw result through.
function maskOrWithhold(mask, value) {
  try {
    return mask(value);
  } catch (error) {
    console.error(`pde.secret-redaction: masking failed; withholding this tool output: ${error}`);
    return withholdValue(value);
  }
}

export default {
  id: "pde.secret-redaction",
  async setup(ctx) {
    const mask = await loadMasker();
    await ctx.tool.hook("execute.after", (event) => {
      // OpenCode error events carry no command output; see tool.ts lines 131-149.
      if (event.status === "completed") event.result = maskOrWithhold(mask, event.result);
    });
  },
};
