# Where the Code Lives

The code is in nine packages under `internal/`; each package's doc
comment says what it holds. Five programs are built from `pdev/`:

- `pde-gh`, from `cmd/pde-gh/`, only calls `ghtool.Main`. The installer
  links `gh`, `pde-gh-guard` and `pde-gh-write` to it.
- `pde-pr-approve`, from `main.go`, only calls `cmd.Main`.
- `request`, from `cmd/request/`, only calls `requesttool.RunCommand`.
- `pde-x-watch`, from `cmd/pde-x-watch/`, only calls `xwatch.WatchDisplay`.
- `dev-helpers`, from `cmd/dev-helpers/`, runs the tool its name picks. The
  installer links `pde-check-branch` to it, which runs `branchcheck.RunCommand`.

`approval` imports no other pdev package, and `terminal` imports only
`approval`. `ghtool` and `requesttool` import only `approval`. Only
`cmd/pde-gh` imports `ghtool`, and only `cmd/request` imports
`requesttool`; `TestToolFamiliesImportOnlySharedPackages` in
`imports_test.go` fails otherwise. `approvaltest` holds the helpers the
tests share, and no program imports it. `cmd` imports `approval` and
`terminal`.
`xwatch` imports no other pdev package, and only `cmd/pde-x-watch` imports it.
`branchcheck` imports only `toolcli`, which holds the exit codes, error lines
and `--json` output every `dev-helpers` tool shares, and only
`cmd/dev-helpers` imports `branchcheck`.
`pde-gh` starts `pde-pr-approve` from its own folder, and `pde-pr-approve`
starts `pde-gh` as the adapter program the registry names, never by import.
`request` starts `pde-pr-approve` from its own folder the same way.
The popup, the terminal prompt, and the phone all return the same answers,
`approval.ChoiceYes` and the others, and `cmd` saves them.

## How the Programs Start

`ghtool.Main` picks the mode from the program name and the first argument,
and `cmd.Main` from the first argument. `requesttool.RunCommand` has one
mode:

| Command | File |
|---|---|
| `gh ...` and `pde-gh-guard ...` | `internal/ghtool/guard.go` |
| `pde-gh-write pr ...` | `internal/ghtool/writecmd.go` |
| `pde-gh approval-adapter prepare` and `run`, the adapter program of `github` | `internal/ghtool/adapter.go` |
| `request [--retry] TOOL ACTION FILE`, which files a request of any registered tool | `internal/requesttool/requesttool.go` |
| `pde-pr-approve --pde-runner ID`, the runner that runs a late approval of any tool | `internal/cmd/runnercmd.go` |
| `pde-pr-approve ID` | `internal/cmd/approvecmd.go` |
| `pde-pr-approve --herdr-popup` and `--herdr-inbox` | `internal/cmd/popupcmd.go` |
| `pde-pr-approve --herdr-notify ID`, the popup and marker for a request | `internal/cmd/herdr.go` |
| `pde-pr-approve --moshi-ask ID`, the phone question | `internal/cmd/moshiaskcmd.go` |

`ghtool.go` and `cmd.go` hold each `Main` and its exit codes, and
`ghtool.go` what `pde-gh` starts of `pde-pr-approve`. `requesttool.go`
holds the exit codes and messages of `request`. `answer.go` saves an
answer from the terminal, the popup, or the phone. `approval/process.go`
starts and stops the detached programs. `ghtool/gh.go` and `cmd/herdr.go`
hold the calls to gh and herdr.

## Where a Change Usually Goes

| To change | Look in |
|---|---|
| Which `gh pr` commands and options are accepted, or how the PR number is found | `internal/ghtool/request.go` |
| What an approval record saves for every tool, its ID and payload hash, when it expires, or the queue order | `internal/approval/record.go` |
| How an approved request runs once, and the run log | `internal/approval/run.go` |
| Which program is a tool's adapter, and the [registry files](adapter-registry.md) | `internal/approval/registry.go` |
| The registry file the installer writes for `github` | `chezmoi/dot_config/pde/approval-adapters.d/github.json.tmpl` |
| The registry file the installer writes for `hub-rules`, and its adapters, which change a hub's `rules.md` or write the `approved.md` of an auto run | `chezmoi/dot_config/pde/approval-adapters.d/hub-rules.json.tmpl`, `hub/src/decisions/rules/approval_adapter.rs` and `hub/src/auto/approval_adapter.rs` |
| The registry file the installer writes for `hub-goals`, and its adapter, which changes a project's goals in `hub-projects.toml` | `chezmoi/dot_config/pde/approval-adapters.d/hub-goals.json.tmpl` and `hub/src/decisions/goals/approval_adapter.rs` |
| The registry file the installer writes for `terms`, and its adapter, which changes the privacy scan's block and allow lists | `chezmoi/dot_config/pde/approval-adapters.d/terms.json.tmpl` and `ci/terms` |
| What `pde-gh` checks and looks up as an adapter program before the user is asked, the `ci/scan` check included, what it saves as the payload, and when it refuses to run one | `internal/ghtool/adapter.go` |
| How an adapter program is started, its timeouts and its reply limit | `internal/approval/execadapter.go` |
| What the popup, phone question and notification draw for a request (`approval.Card`), and which cards CheckCard rejects | `internal/approval/card.go` |
| The context lines on the popup and the phone | `internal/approval/text.go` |
| The card of a GitHub request, how it lists the options, or its approval text | `internal/ghtool/text.go` |
| Where the open popup's workspace is saved | `internal/approval/popup.go` |
| How the popup looks | `internal/terminal/popup.go` |
| What a key or tap does in the popup | `internal/terminal/input.go` |
| The question of `pde-pr-approve ID` | `internal/terminal/prompt.go` |
| What happens after an answer | `internal/cmd/answer.go` |
| The Herdr popup request, notification, or sidebar marker | `internal/cmd/herdr.go` |
| Which `gh` commands the guard refuses | `internal/ghtool/guard.go` |
| How the inbox checks other Herdr machines | `internal/cmd/machines.go` |
| The popup that shows other machines | `internal/terminal/others.go` |
| How `gh` is found and run | `internal/ghtool/gh.go` |
| The X watch's limits, how often it checks, or its notice text | `internal/xwatch/watch.go` |
| How the X watch counts each client's windows | `internal/xwatch/xres.go` |
| The branch name rule of `pde-check-branch`, or its refusal text | `internal/branchcheck/branchcheck.go` |
| The exit codes, error lines or `--json` object every `dev-helpers` tool shares | `internal/toolcli/toolcli.go` |
| How a merge or a new PR keeps a stack in order, and the merge of a PR in a GitHub stack | `internal/ghtool/stack.go` |
| The wait, rerun results, and exit codes of `pde-gh-write` | `internal/ghtool/writecmd.go` and `internal/ghtool/ghtool.go` |
| The wait, rerun results, exit codes and messages of `request` | `internal/requesttool/requesttool.go` |
| An option that a new `gh` adds to a `gh pr` command | `targetFlags` in `internal/ghtool/request.go`, with whether it takes a value; title, body, body file, and repository options are in `valueFlags` |

## Changes That Lose Waiting Requests

A request that is waiting when pdev is rebuilt must still be found by the
new build. The request ID is a hash of the tool, the action, the request
as the tool filed it, and the directory (`approval.BuildRecordID`). For
GitHub the filed request is `ghtool.filedCommand` as JSON, which holds the
command's arguments and the text of its body file.
The record is saved as JSON with the tags in `approval.Record`, and a
GitHub payload with the tags in `approvedCommand` in
`internal/ghtool/adapter.go`. Changing what goes into the ID or a tag
makes the new build miss requests saved by the old one, and changing
`approval.RecordVersion` makes it refuse them.

## Tests

Tests sit in the package of the code they check. Tests in `cmd`,
`ghtool` and `requesttool` replace package variables, such as
`answerTimeout`, and set environment variables such as `PATH` and
`XDG_STATE_HOME`, so they do not run in parallel. The `ghtool` tests
register their own test binary as the
adapter program of `github`, and `TestMain` runs `Main` when the binary
starts that way. A value such as `mergePoll` reaches that second process
through an environment variable that only test code reads.

### What the Tests Protect

Each approval promise, and the tests that fail when it breaks:

| Promise | Tests |
|---|---|
| gh posts the text the approver saw | `TestParseReadsEveryFlagForm`, `TestPostsApprovedTextAfterFileChanges` |
| A request whose meaning to gh is unclear is refused | `TestParseRejectsUnsafeRequests` |
| `gh` acts on the PR number and the repository the card showed, so a command with no PR number is refused | `TestRunNamesSavedRepoToGH`, `TestRequestWriteRefusesMissingPRNumber`, `TestPrepareRefusesMissingPRNumber` |
| The popup's first screen and the phone question hold every option of a GitHub command | `TestBuildPRCardKeepsScreens`, `TestCardRepeatsOptionsCutFromHeader`, `TestPrepareRefusesOptionsBeyondFirstScreen` |
| Only an ID of the saved form reaches a record file or a lock | `TestCheckRecordIDAcceptsOnlyHashes`, `TestLoadRecordRefusesPathInID`, `TestLockRefusesIDOutsideStateFolder` |
| An approval covers one command, text, and directory | `TestRequestIDChangesWithPostedText`, `TestOtherDirectoryNeedsNewApproval` |
| Only a typed yes or a second tap approves | `TestPromptNeedsDeliberateAnswer`, `TestPopupRejectsLoneY`, `TestPopupDiscardsEarlyInput`, `TestPopupAppliesTapAndSettleRules` |
| A later answer cannot change a decision | `TestLateYesKeepsDeclinedRequest`, `TestMoshiAnswersPendingRequest` |
| A popup moves on once its request is answered elsewhere or expires, and saves nothing | `TestPopupMovesOnKeepingNextKey`, `TestPopupClosesUnsavedWhenRequestExpires` |
| A request answered in the popup within 30 seconds never reaches the phone | `TestPhoneWaitsForPopupInHerdr` |
| A declined or interrupted request never runs gh | `TestDecidedRequestsNeverRunGH` |
| A comment typed after a popup decline reaches the agent's rerun | `TestPopupDeclineSavesTypedComment`, `TestDeclinedRerunPrintsUserComment` |
| An adapter program starts from the registry with an argument list, and a run that times out or replies badly is never saved as ran | `TestExecAdapterStartsProgramWithoutShell`, `TestExecAdapterRejectsBadReplies`, `TestRunApprovedInterruptsUntrustedRuns` |
| A payload changed after approval, an adapter the registry does not name, or a runner of another tool, never runs | `TestRunApprovedChecksRecordBeforeRun` |
| A GitHub request never runs with an action other than its gh subcommand, and a run without gh is saved as a failure that changed nothing | `TestRunRefusesPayloadItCannotTrust`, `TestRunWithoutGHSavesUnchangedFailure` |
| No tool, `github` included, has an adapter without a registry file | `TestFindAdapterRefusesUnregisteredTool`, `TestRequestWriteNeedsRegistryFile`, `TestAdapterFileNamesInstalledProgram` in `pde-installer` |
| `pde-gh` answers the adapter program's two messages, and the approval text shows the request ID pdev sent | `TestPrepareRepliesWithPayloadAndCard`, `TestRunStartsGHInRequestDirectory`, `TestExecAdapterSendsPrepareRecordID` |
| GitHub's adapter builds what it shows and what it runs from the same gh arguments, and runs the checkout's `ci/scan` check itself, whichever program filed the request | `TestPrepareShowsAndSavesFiledArgs`, `TestPrepareRefusesTextFailingCheckoutScan` |
| `request` runs an approved change once, and reruns print the saved result | `TestRequestRerunPrintsResultWithoutRun` |
| A change approved after `request` stops waiting still runs once, from the runner `request` started | `TestRequestRerunReadsLateYesResult` |
| A request that `request` filed and the user declined never runs its adapter | `TestRequestDeclinedExitsFourWithoutRun` |
| `request --retry` asks again only after a run that failed and changed nothing | `TestRequestRerunExitsFiveAfterFailure`, `TestRetryOptionMakesNewRequest`, `TestRetryOptionNeverRerunsInterruptedRun` |
| A refused or failed prepare saves nothing, and the two exit with different codes | `TestRequestFailedPrepareSavesNothing`, `TestRequestTellsRefusalFromBadReply` |
| `request` files nothing for a tool no registry file names | `TestRequestForUnregisteredToolFilesNothing` |
| A registry tool name holds only the characters `moshi-hook` allows | `TestFindAdapterRefusesBadToolNames`, `TestFindAdapterAccepts32CharacterTool` |
| A request file of another version is never answered or run | `TestLoadRecordRefusesOtherVersions` |
| Only a card that asks on the phone starts a phone question | `TestStartWaitingProgramsHonorsCardPhone` |
| A dismissed request comes back when the agent asks again, and Esc or Up never closes the popup | `TestRerunShowsDismissedRequestAgain`, `TestPopupIgnoresEscKey` |
| gh runs at most once per approval | `TestRerunReportsResultWithoutRunningAgain`, `TestConcurrentRunsCallGHOnce`, `TestRerunSurvivesFailedRepoLookup` |
| An approval expires four hours after its last change | `TestExpiredApprovalNeedsNewAnswer` |
| Only a failed run can be asked again, and the rerun says how | `TestRetryAsksAgainOnlyAfterFailure`, `TestFailedRunRerunNamesRetryOption` |
| Restarting the runner or phone question keeps the request's age | `TestRunnerRestartKeepsRequestAge`, `TestMoshiRerunRestartsDeadAsk` |
| An approval given after the agent stops waiting still runs, for any tool and without gh on `PATH` | `TestRunnerRunsRegisteredProgramOnceApproved`, `TestRunUsesSavedGHWithoutPATH`, `TestApprovalRestartsDeadRunner` |
| Only the real gh runs, never one in the checkout | `TestRealGHIgnoresEmptyPATHEntry` |
| The phone question and the notification title name a request by its tool, and the terminal question and the inbox's notification name no tool | `TestMoshiAskSendsSourceAndLabel`, `TestNotificationTitleNamesToolAndComputer`, `TestAskYesNoNamesNoTool`, `TestInboxNotifiesWhenNothingWaits` |
| `gh` refuses pull request writes, and its names pick the right mode | `TestFindRefusalCoversWritesAndReads`, `TestMainPicksModeByName` |
| Ctrl+b a opens the popup or logs why it cannot | `TestInboxFindsHerdrBesideItself`, `TestMainPicksEntryMode` |
| Ctrl+b a closes any approval popup and a new request one out of sight, never another tool's | `TestInboxClosesOpenApprovalPopup`, `TestNotifyRequestClosesOnlyHiddenPopup`, `TestInboxMovesToOtherToolsPopup` |
| One approval merges one PR of a stack, never the PRs below it | `TestMergeRefusesMidStackPR` |
| A PR in a GitHub stack merges through GitHub's merge API for stacks | `TestStackedMergeUsesMergeAsyncAPI` |
| After a merge, PRs based on its branch move to its base, unless GitHub moves them | `TestMergeMovesUnstackedDependentsToBase`, `TestMergeStackedFailureReportedWithoutMoves` |
| A plain merge says the PR merged, unless `--auto` only queued it | `TestMergePlainReportsMergeUnlessAuto` |
| A failed merge call counts as a merge only when GitHub then shows the PR merged | `TestMergeFailureFollowsPRState` |
| After a merge, `card merged` gets the PR's URL, even when `card` is only in this program's folder, and a failure of `card` only warns | `TestMergeRunsCardOnlyWhenMerged`, `TestMergeOnlyWarnsWhenCardFails`, `TestMergeFindsCardBesideProgram` |
| A new PR's base branch is the default branch or has an open PR | `TestCreateRefusesBaseWithoutOpenPR` |
