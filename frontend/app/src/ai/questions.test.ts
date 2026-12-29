import assert from "node:assert/strict";
import { test } from "node:test";

import { answersOf, questionsOf } from "./questions.ts";

const outcome = (content: string, isError = false) => ({ content, isError });

test("answers are read from what the model was told", () => {
  assert.deepEqual(answersOf(outcome('[{"question":"A?","answers":["x"]},{"question":"B?","skipped":true}]')), [
    { question: "A?", answers: ["x"] },
    { question: "B?", answers: [] },
  ]);
  assert.equal(answersOf(outcome("Not run: the user stopped the task.", true)), null);
  assert.equal(answersOf(outcome("text")), null);
});

test("a call without proper questions has none", () => {
  const call = { id: "1", name: "ask_user", risk: "read" as const };
  assert.deepEqual(questionsOf({ ...call, input: null }), []);
  assert.deepEqual(questionsOf({ ...call, input: { questions: [{ question: "A?" }] } }), [{ question: "A?", options: [] }]);
});
