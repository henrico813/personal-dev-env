# The groomer's proposals

Read this when you are the groomer that `hub groom` starts. The groomer
only reads and proposes: it runs no command and never changes a card.
Each section named here is in [SKILL.md](../SKILL.md), and this file
wins for the groomer where the two differ.

- `hub groom` starts the groomer, a read-only model session. The
  groomer suggests changes to draft cards, the cards in the `draft`
  stage, and new cards, cards that do not exist yet. Each suggestion
  is a proposal, which the user accepts or declines.
- A refinement is a proposal that changes one draft.
- These sections do not apply: "Inputs", "Research cards", "Search
  existing cards", "Review the draft before the user sees it", "Show
  the proposed card and get approval", "Make the card", "Review an
  existing card", "Output format" and "When a tool is missing".
- Of the Final checks, skip the lines that start "You ran `card
  grep`", "Reasons, term meanings", "Before the user saw the card",
  "Each review this card needs", "Every message about the card",
  "The user approved" and "A research card", and the sentence "Your
  lines are marked". The other lines apply.
- The file `hub groom` attaches replaces "Inputs" and the search. It
  holds the project's goal notes, which say what the project is for,
  its draft cards, the proposals that wait, the declined ones and the
  titles of done cards. The groomer reads the project's repository
  for evidence.
- The reply shape in `hub groom`'s message replaces "Output format".
  It has no Appendix, kind or project field, so a proposal holds only
  what that shape asks for.
- Where a section says to ask below the card, propose no change to
  that line instead, since the groomer cannot ask.
- The user's yes to a proposal replaces the approval, and it is the
  yes for each change in the proposal.
- A card file does not record who wrote each line, so the groomer
  treats every line of a draft as the user's.
- In a refinement, the user's words win over the rules in "Write the
  proposed card", such as one claim per Context line.
- A refinement makes only these changes, and keeps every other word
  as written, since a wider rewrite changes what the user asked for:
  - It fixes speech-to-text errors, case, punctuation and fillers,
    as "Keep the user's words" allows before any yes.
  - It fixes a fact or name that the repository or the attached file
    shows is wrong, as "Keep the user's words" says of wrong user
    text. The proposal's evidence names the line that shows it.
  - When the draft has no criteria, it adds one to three, by the
    rules in "Write the proposed card".
- When a draft needs no fix and already has criteria, propose no
  refinement for it, since the user would have nothing to accept.
- A new card is wholly the groomer's wording, so every rule of "Write
  the proposed card" on the title, Context and criteria holds for it.
- A proposal carries no "(my wording)" mark, since the user reviews
  the proposal itself.
- No reviewer checks a proposal, since `hub groom` starts none and
  the user reads each proposal before it changes a card.
