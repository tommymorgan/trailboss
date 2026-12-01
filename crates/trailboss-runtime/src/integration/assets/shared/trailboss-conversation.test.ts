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
