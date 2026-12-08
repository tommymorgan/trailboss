import { expect, test } from "bun:test";
import { asksForReply, endsWithQuestion } from "./trailboss-conversation";

const CARL_REPLY = [
  "**Decision A:** keep the current wording.",
  "",
  "**Next:** reply with three answers: \"post\" or \"edit\" for the Carl reply, then one letter for each decision. Example: \"post, A, A\".",
  "",
  "Mon Nov 30 2026, CST",
].join("\n");

test("asksForReply recognizes a direct reply request that has no question mark", () => {
  expect(asksForReply(CARL_REPLY)).toBe(true);
  expect(asksForReply("Two options.\n\nTell me which one you want.\n\nNov 30, 2026 7:27:07 PM CST")).toBe(true);
  expect(asksForReply("Staged.\n\n_Let me know if_ the copy reads right.")).toBe(true);
  expect(asksForReply("Draft ready.\n\nNext: confirm whether I should post it.")).toBe(true);
  expect(asksForReply("Built it. Pick one: A or B.")).toBe(true);
});

test("asksForReply finds a request after a question mark or on its own line of the last paragraph", () => {
  expect(asksForReply("Should I post it? Reply with yes or no.")).toBe(true);
  expect(asksForReply("Options:\n- A: keep\n- B: change\nReply with A or B.")).toBe(true);
  expect(asksForReply("Drafts ready.\n\nChoices:\n- A: keep\n- Reply with A or B.")).toBe(true);
  expect(asksForReply("Drafts ready.\n\n* Keep it\n1. Reply with A or B.")).toBe(true);
  expect(asksForReply("Drafts ready.\n\n- Keep it\n2) **Next:** pick one.")).toBe(true);
  expect(asksForReply("Drafts ready.\n\n> _Tell me which_ one to post.")).toBe(true);
});

test("asksForReply keeps the question-mark rule and strips trailing date lines", () => {
  expect(asksForReply("Should I start building it now?\n\nNov 18, 2026 2:54:00 PM CST")).toBe(true);
  expect(asksForReply("Install it now?\n\nWed Nov 18 02:54:00 PM CST 2026")).toBe(true);
  expect(asksForReply("Ship it?\n\nMon Nov 30 2026, CST")).toBe(true);
  expect(asksForReply("Done.\n\nWhat changed in 2026?")).toBe(true);
  expect(endsWithQuestion("Ship it?\n\nMon Nov 30 2026, CST")).toBe(true);
});

test("asksForReply stays false for replies that do not ask the user", () => {
  expect(asksForReply("Next: nothing needed; I'll report when the worker finishes.")).toBe(false);
  expect(asksForReply("Next: I'll reply with the results when the worker finishes.")).toBe(false);
  expect(asksForReply("Worker started.\n\n**Next:**")).toBe(false);
  expect(asksForReply("Worker started.\n\n## Decisions\n\n### Decision A")).toBe(false);
  expect(asksForReply("You asked: \"should I post it?\"\n\nPosted. The worker is still running.")).toBe(false);
  expect(asksForReply("Ship it?\n\nReleased in November 2026.")).toBe(false);
  expect(asksForReply("Reply to Carl is posted.")).toBe(false);
  expect(asksForReply("Options:\n- A: keep\n- B: change\nI chose A.")).toBe(false);
  expect(asksForReply(undefined)).toBe(false);
  expect(asksForReply(42)).toBe(false);
});

test("asksForReply recognizes a \"Waiting on you\" line anywhere in the reply", () => {
  const reply = "The CI rerun is running.\n\nState:\n- Waiting on you:\n  - CV (learning):\n    1. Tick box\n- Running: CI.\n\n2026-12-08 13:43:35 CST";
  expect(asksForReply(reply)).toBe(true);
  expect(asksForReply("**Waiting on you**\n\nThe PR review.\n\nDone otherwise.")).toBe(true);
  expect(asksForReply("Built.\n\n* waiting on you: approve the deploy\n\nCI is green.")).toBe(true);
  expect(asksForReply("Built it, and nothing is waiting on you right now.\n\nCI is green.")).toBe(false);
  expect(asksForReply("Built.\n\nWaiting on CI before the next step.")).toBe(false);
});

const ADMIN_RECEIPT_REPLY = "**The admin receipt preview needs one decision from you.** The change passed 47 database tests.\n\n**A. Approve one isolated draft PR preview and the CI change needed to seed two synthetic, canceled receipts?**\n\n1. **Approve (recommended).** After review, open the draft. If this requires new permissions, stop and bring that back to you.\n2. **Keep it local.** Finish review, but leave the PR unopened.\n\nTue Dec 8, 2026, 2:04:50 PM CST";

test("asksForReply recognizes a question followed only by its answer options", () => {
  expect(asksForReply(ADMIN_RECEIPT_REPLY)).toBe(true);
  expect(asksForReply([
    "Two decisions.",
    "",
    "**A. Post the draft?**",
    "1. Post it.",
    "2. Edit first,",
    "   then post.",
    "",
    "_B. Which branch?_",
    "",
    "a) `master`",
    "b) `release`",
    "",
    "2026-12-08 13:43:35 CST",
  ].join("\n"))).toBe(true);
  expect(asksForReply("Ship it?\n\n1. Yes\n2. No\n\nDec 8, 2026 1:56:10 PM CST")).toBe(true);
});

test("asksForReply ignores a question followed by ordinary prose", () => {
  expect(asksForReply("Should it ship?\n\nI decided it should. The deploy ran.\n\nTue Dec 8, 2026, 2:04:50 PM CST")).toBe(false);
  expect(asksForReply("Why did it fail?\n\n1. The cache was stale.\n\nI cleared it and reran CI.")).toBe(false);
});

test("asksForReply accepts a \"Waiting on you\" heading and ignores an empty value", () => {
  expect(asksForReply("Status.\n\n## Waiting on you\n\n- The deploy approval.\n\nCI is green.")).toBe(true);
  expect(asksForReply("Status.\n\n###### **Waiting on you:** the PR review.\n\nDone.")).toBe(true);
  expect(asksForReply("State:\n- Waiting on you:\n  - Approve the deploy\n- Running: CI.")).toBe(true);
  for (const value of ["none", "Nothing.", "n/a", "-", "\u2014", "**None**", "_nothing._"]) {
    expect(asksForReply(`State:\n- Waiting on you: ${value}\n- Running: CI.`)).toBe(false);
    expect(asksForReply(`State:\n- **Waiting on you:** ${value}\n- Running: CI.`)).toBe(false);
  }
});

test("asksForReply needs at least two numbered or lettered options after a question", () => {
  expect(asksForReply("Released.\n\n**What changed?**\n\n- Fixed X\n- Added Y")).toBe(false);
  expect(asksForReply("Ship it?\n\n1. Yes")).toBe(false);
  expect(asksForReply("Ship it?\n\nA. Yes\nB. No")).toBe(true);
  expect(asksForReply("Ship it?\n\n1) Yes\n2) No")).toBe(true);
  expect(asksForReply("Ship it?\n\n1. Yes\n- also tag it\n2. No")).toBe(false);
});
