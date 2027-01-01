// Adds /artifacts to an OpenCode hub. It lists the plans, design docs and
// research notes that wait on the user's review. The user reads
// one, comments on a line or the whole file, and approves or rejects it, and
// the hub delivers each to the worker with `hub send`. The screen's logic is
// regent's own, loaded from the copy pde-installer keeps in
// ~/.local/share/pde/regent, so both hubs list and decide the same way.
import { homedir } from "node:os";
import { join } from "node:path";
import { addArtifactScreen } from "./view.jsx";

const REGENT = join(homedir(), ".local", "share", "pde", "regent");

export default {
  id: "pde.artifacts",
  async setup(api) {
    let regent;
    try {
      const [panel, service, exec] = await Promise.all([
        import(join(REGENT, "artifact-panel.ts")),
        import(join(REGENT, "artifact-service.ts")),
        import(join(REGENT, "exec.ts")),
      ]);
      regent = { ...panel, ...service, ...exec };
    } catch {
      // A client install has no regent, so it has no hub and no /artifacts.
      return;
    }
    const stateHome = process.env.XDG_STATE_HOME || join(homedir(), ".local", "state");
    const service = regent.makeArtifactService(regent.makeProcessExec(), stateHome, process.env.HERDR_PANE_ID || null);
    // Workers get HUB_RUN too, so only the pane the run records as its hub lists artifacts.
    const findRun = () => regent.findHubRun(process.env.HUB_RUN, process.env.HERDR_PANE_ID);
    addArtifactScreen(api, { regent, service, findRun });
  },
};
