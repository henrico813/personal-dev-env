/**
 * Shell commands that regent and the OpenCode plugin both refuse before they
 * run. regent imports this file from its install; chezmoi installs it for
 * OpenCode as `~/.config/opencode/pde-command-rules.js` from
 * `chezmoi/dot_config/opencode/pde-command-rules.js.tmpl`. It must stay plain
 * JavaScript with no imports, since OpenCode loads it as it is. Read
 * `findScratchDelete` first.
 */

/** The text the model reads in place of a refused scratch delete. */
export const SCRATCH_DELETE_REFUSAL =
  "refused: this deletes other sessions' scratch folders in ~/.local/state; delete your own folder by its full path, such as rm -rf ~/.local/state/pde-work.AbC123";

// A wildcard in a scratch folder's name, such as `pde-work.*`, the shell's or
// find's -name. The families are the names sessions give mktemp.
const SCRATCH_GLOB = /(?:^|\/)(?:pde-card|auto-run|pde-work|herdr-hub|pde-q)\.[^/]*[*?[]/;
// The folder that holds every session's scratch folders, with or without a trailing slash.
const STATE_ROOT = /(?:^|\/)\.local\/state\/?$/;
// A wildcard in the name of a folder right under it, such as `~/.local/state/*`.
// A wildcard deeper down, inside one session's own folder, passes.
const STATE_CHILD_GLOB = /\.local\/state\/[^/]*[*?[]/;

/**
 * Returns the refusal for a command that deletes many scratch folders at once,
 * or null. That is `rm -r` or `find -delete` on a wildcard that names a scratch
 * folder or reaches into `~/.local/state`, or on `~/.local/state` itself, as in
 * `rm -rf ~/.local/state/pde-work.*`. One folder by its full path passes.
 */
export function findScratchDelete(command) {
  for (const words of splitSimpleCommands(command)) {
    const deletes = isRecursiveRm(words) || isFindDelete(words);
    if (deletes && words.some(isScratchTarget)) return SCRATCH_DELETE_REFUSAL;
  }
  return null;
}

// Splits on `;`, `&&`, `||` and line breaks, then on spaces, and drops quotes,
// since `'pde-work.*'` reaches find's -name as `pde-work.*`. A pipeline stays
// whole, so `find ... | xargs rm -rf` keeps its target beside its rm.
function splitSimpleCommands(command) {
  return command
    .split(/;|&&|\|\||\n/)
    .map((part) => part.trim().split(/\s+/).filter(Boolean).map((word) => word.replace(/["']/g, "")))
    .filter((words) => words.length > 0);
}

function isRecursiveRm(words) {
  const rm = words.findIndex((word) => /^\(?\\?rm$/.test(word) || word.endsWith("/rm"));
  if (rm === -1) return false;
  return words.slice(rm + 1).some((word) => word === "--recursive" || /^-[A-Za-z]*[rR]/.test(word));
}

function isFindDelete(words) {
  const isFind = words.some((word) => word === "find" || word.endsWith("/find"));
  return isFind && words.includes("-delete");
}

function isScratchTarget(word) {
  return STATE_ROOT.test(word) || STATE_CHILD_GLOB.test(word) || SCRATCH_GLOB.test(word);
}
