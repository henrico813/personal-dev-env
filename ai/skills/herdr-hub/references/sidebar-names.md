# Sidebar names

Read this when your agent's name is wrong, when a card's worker
needs a workspace or a rename, or for the order of hubs in the
sidebar.

- `hub handoff`, `hub adopt` and `hub auto now` move every hub's
  workspace on this machine to the top of the sidebar, as `hub gather`
  does. The user presses `ctrl+b shift+h`, or runs `hub go`, to show
  the next hub in sidebar order, wrapping to the first.

- A card's worker gets its own workspace, named
  `<card key> <one word>`, such as `demo-007 approvals`. Cards that
  belong together share one workspace, named `<project> <topic>`, such
  as `demo review-tools`. `hub start` and `hub launch` place a card's
  worker by this rule. For a shared workspace, pass
  `--workspace <label>` to `hub launch`. `hub start` takes none, so
  follow A shared workspace of [start-workers.md](start-workers.md).
  Work with no card gets a tab in your workspace.
- Name each tab after its agent. Name a card's agent
  `<card key>-<role>`, such as `demo-007-impl`, so `hub status`
  maps it to its card. This holds for every worker, adopted sessions
  included. Name a hub's own agent `<word>-hub-<n>` instead. When a
  name is wrong, rename the agent and its tab to the right one. The
  tab ID is `.result.agent.tab_id` of `herdr agent get <old name>`:

      herdr agent rename <old name> <new name>
      herdr tab rename <tab ID> <new name>
