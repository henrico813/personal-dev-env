# Where the Code Lives

The code is in nine packages under `internal/`; each package's doc
comment says what it holds. Five programs are built from `pdev/`:

- `pde-gh`, from `cmd/pde-gh/`, only calls `ghtool.Main`. The installer
  links `gh`, `pde-gh-guard` and `pde-gh-write` to it.
- `pde-pr-approve`, from `main.go`, only calls `cmd.Main`.
- `request-approval`, from `cmd/request-approval/`, only calls
  `requesttool.RunCommand`.
- `pde-x-watch`, from `cmd/pde-x-watch/`, only calls `xwatch.WatchDisplay`.
- `dev-helpers`, from `cmd/dev-helpers/`, runs the tool its name picks. The
  installer links `pde-check-branch` to it, which runs `branchcheck.RunCommand`.

`approval` imports no other pdev package, and `terminal` imports only
`approval`. `ghtool` and `requesttool` import only `approval`; only
`cmd/pde-gh` imports `ghtool`, and only `cmd/request-approval` imports
`requesttool`. `TestToolFamiliesImportOnlySharedPackages` in
`imports_test.go` fails otherwise. `cmd` imports `approval` and `terminal`.
`xwatch` imports no other pdev package, and only `cmd/pde-x-watch` imports it.
`branchcheck` imports only `toolcli`, which holds the exit codes, error lines
and `--json` output every `dev-helpers` tool shares, and only
`cmd/dev-helpers` imports `branchcheck`.
`pde-gh` and `request-approval` each start the `pde-pr-approve` that sits
in their own folder. `pde-pr-approve` starts them back the same way. None of
the three imports another's package. The popup, the terminal prompt, and
the phone all return the same answers, `approval.ChoiceYes` and the
others, and `cmd` saves them.

## How the Programs Start

`ghtool.Main` picks the mode from the program name and the first argument,
and `cmd.Main` and `requesttool.RunCommand` from the first argument:

| Command | File |
|---|---|
| `gh ...` and `pde-gh-guard ...` | `internal/ghtool/guard.go` |
| `pde-gh-write pr ...` | `internal/ghtool/writecmd.go` |
| `pde-gh --pde-runner ID`, the runner that runs a late approval | `internal/ghtool/runnercmd.go` |
| `request-approval TOOL ACTION FILE` and `request-approval --pde-runner ID` | `internal/requesttool/requesttool.go` |
| `pde-pr-approve ID` | `internal/cmd/approvecmd.go` |
| `pde-pr-approve --herdr-popup` and `--herdr-inbox` | `internal/cmd/popupcmd.go` |
| `pde-pr-approve --herdr-notify ID`, the popup and marker for a request | `internal/cmd/herdr.go` |
| `pde-pr-approve --moshi-ask ID`, the phone question | `internal/cmd/moshiaskcmd.go` |

`ghtool.go` and `cmd.go` hold each `Main` and its exit codes, and what each
program starts of the other. `requesttool.go` holds `request-approval`'s
commands, exit codes and messages. The adapter calls and the saved
requests it uses are in `approval/`. `answer.go` saves an answer from the
terminal, the popup, or the phone. `approval/process.go` starts and stops
the detached programs. `ghtool/gh.go` and `cmd/herdr.go` hold the calls to gh
and herdr.

## Where a Change Usually Goes

| To change | Look in |
|---|---|
| Which `gh pr` commands and options are accepted, or how the PR number is found | `internal/approval/request.go` |
| What a record saves, or when it expires | `internal/approval/record.go` |
| Which requests the popup and inbox list, and in what order | `internal/approval/queue.go` |
| What the popup, the phone question and the runner need from a saved request | `internal/approval/saved.go` |
| How an approved request runs once, and the run log | `internal/approval/run.go` |
| How a request is saved as an envelope, its ID and its payload hash | `internal/approval/envelope.go` |
| Which program is a tool's adapter, and the registry files | `internal/approval/registry.go` |
| How an adapter program is started, its timeouts and its reply limit | `internal/approval/execadapter.go` |
| What the popup, phone question and notification draw for a request (`approval.Card`), and which cards CheckCard rejects | `internal/approval/card.go` |
| The card of a GitHub request, the context lines on the popup and the phone, or the approval text | `internal/approval/text.go` |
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
| The wait, rerun results, and exit codes | `internal/ghtool/writecmd.go` and `internal/ghtool/ghtool.go` |
| The wait, rerun results, and exit codes of `request-approval` | `internal/requesttool/requesttool.go` |
| An option that a new `gh` adds to a `gh pr` command | `targetFlags` in `internal/approval/request.go`, with whether it takes a value; title, body, body file, and repository options are in `valueFlags` |

## Changes That Lose Waiting Requests

A request that is waiting when pdev is rebuilt must still be found by the
new build. A GitHub request's ID is a hash of the command, title, body,
and directory (`approval.RequestID`). Another tool's request gets its ID
from `approval.BuildEnvelopeID`. Every request is saved in
`pde/approval/` as JSON with the tags in `approval.Shared`,
`approval.Envelope` and, in a GitHub envelope's payload, `approval.Record`.
Changing the ID, a tag or the folder makes the new build miss requests
saved by the old one.

## Tests

Tests sit in the package of the code they check. Tests in `cmd`,
`ghtool` and `requesttool` replace package variables, such as
`answerTimeout`, and set environment variables such as `PATH` and
`XDG_STATE_HOME`, so they do not run in parallel.

### What the Tests Protect

Each approval promise, and the tests that fail when it breaks:

| Promise | Tests |
|---|---|
| gh posts the text the approver saw | `TestParseReadsEveryFlagForm`, `TestPostsApprovedTextAfterFileChanges` |
| A request whose meaning to gh is unclear is refused | `TestParseRejectsUnsafeRequests` |
| An approval covers one command, text, and directory | `TestRequestIDChangesWithPostedText`, `TestOtherDirectoryNeedsNewApproval` |
| Only a typed yes or a second tap approves | `TestPromptNeedsDeliberateAnswer`, `TestPopupRejectsLoneY`, `TestPopupDiscardsEarlyInput`, `TestPopupAppliesTapAndSettleRules` |
| A later answer cannot change a decision | `TestLateYesKeepsDeclinedRequest`, `TestMoshiAnswersPendingRequest` |
| A popup moves on once its request is answered elsewhere or expires, and saves nothing | `TestPopupMovesOnKeepingNextKey`, `TestPopupClosesUnsavedWhenRequestExpires` |
| A request answered in the popup within 30 seconds never reaches the phone | `TestPhoneWaitsForPopupInHerdr` |
| A declined or interrupted request never runs gh | `TestDecidedRequestsNeverRunGH` |
| An adapter program starts from the registry with an argument list, and a run that times out or replies badly is never saved as ran | `TestExecAdapterStartsProgramWithoutShell`, `TestExecAdapterRejectsBadReplies`, `TestRunApprovedInterruptsUntrustedRuns` |
| A payload changed after approval, an adapter the registry does not name, or a runner of another tool, never runs | `TestRunApprovedChecksEnvelopeBeforeRun` |
| A GitHub request saved with Save shows in the queue and runs once through the GitHub runner, and never with an Action other than its gh subcommand. Another tool's envelope that names the GitHub adapter never runs | `TestSavedRecordQueuesAndRunsOnce`, `TestRunApprovedRunsGitHubEnvelope`, `TestCheckReadyRefusesMismatchedAction`, `TestRunApprovedChecksEnvelopeBeforeRun` |
| A dismissed request comes back when the agent asks again, and Esc or Up never closes the popup | `TestRerunShowsDismissedRequestAgain`, `TestPopupIgnoresEscKey` |
| gh runs at most once per approval | `TestRerunReportsResultWithoutRunningAgain`, `TestConcurrentRunsCallGHOnce`, `TestRerunSurvivesFailedRepoLookup` |
| An approval expires four hours after its last change | `TestExpiredApprovalNeedsNewAnswer` |
| Only a failed run can be asked again, and the rerun says how | `TestRetryAsksAgainOnlyAfterFailure`, `TestFailedRunRerunNamesRetryOption` |
| Restarting the runner or phone question keeps the request's age | `TestRunnerRestartKeepsRequestAge`, `TestMoshiRerunRestartsDeadAsk` |
| An approval given after the agent stops waiting still runs | `TestRunnerSavesApprovedOutputForRerun`, `TestApprovalRestartsDeadRunner` |
| An approval starts pde-gh for a GitHub request and request-approval for any other, with `--pde-runner` and the request's ID | `TestRecordAnswerStartsRunnerByKind` |
| request-approval runs an approved change once, and reruns print the saved result | `TestRerunReadsResultWithoutRunningAgain` |
| A change approved after request-approval stops waiting still runs once, from its runner | `TestLateYesResultReachesAgentRerun`, `TestAnswerStartsRequestApprovalRunner` |
| A declined request never runs its adapter | `TestDeclinedRequestExitsFourWithoutRun` |
| `--retry` asks again only after a run that failed and changed nothing | `TestRerunAfterFailedRunExitsFive`, `TestRetryMakesNewRequest`, `TestRetryNeverRerunsInterruptedRun` |
| A refused or failed prepare saves nothing | `TestFailedPrepareExitsWithoutSaving` |
| A registry tool name holds only the characters moshi-hook allows | `TestFindAdapterRefusesCapitalToolName` |
| Only the real gh runs, never one in the checkout | `TestRealGHIgnoresEmptyPATHEntry` |
| `gh` refuses pull request writes, and its names pick the right mode | `TestFindRefusalCoversWritesAndReads`, `TestMainPicksModeByName` |
| Ctrl+b a opens the popup or logs why it cannot | `TestInboxFindsHerdrBesideItself`, `TestMainPicksEntryMode` |
| One approval merges one PR of a stack, never the PRs below it | `TestMergeRefusesMidStackPR` |
| A PR in a GitHub stack merges through GitHub's merge API for stacks | `TestStackedMergeUsesMergeAsyncAPI` |
| After a merge, PRs based on its branch move to its base, unless GitHub moves them | `TestMergeMovesUnstackedDependentsToBase`, `TestMergeStackedFailureReportedWithoutMoves` |
| A plain merge says the PR merged, unless `--auto` only queued it | `TestMergePlainReportsMergeUnlessAuto` |
| A failed merge call counts as a merge only when GitHub then shows the PR merged | `TestMergeFailureFollowsPRState` |
| After a merge, `card merged` gets the PR's URL, even when `card` is only in this program's folder, and a failure of `card` only warns | `TestMergeRunsCardOnlyWhenMerged`, `TestMergeOnlyWarnsWhenCardFails`, `TestMergeFindsCardBesideProgram` |
| A new PR's base branch is the default branch or has an open PR | `TestCreateRefusesBaseWithoutOpenPR` |
