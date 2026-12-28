import { deepEqual, equal } from "node:assert/strict";
import { mock, test } from "node:test";

import { MAX_PAST, MAX_TOASTS, ToastQueue } from "./toasts.ts";

test("shows, notifies and dismisses", () => {
  const queue = new ToastQueue();
  let changes = 0;
  const stop = queue.subscribe(() => (changes += 1));
  const id = queue.show({ title: "Saved", duration: 0 });
  equal(queue.items()[0]?.tone, "info");
  queue.dismiss(id);
  queue.dismiss(id);
  deepEqual(queue.items(), []);
  equal(changes, 2);
  stop();
});

test("keeps only the newest toasts", () => {
  const queue = new ToastQueue();
  for (let index = 0; index < MAX_TOASTS + 2; index += 1) queue.show({ title: `t${index}`, duration: 0 });
  deepEqual(
    queue.items().map((item) => item.title),
    ["t2", "t3", "t4", "t5"],
  );
});

test("goes away after its duration unless held", () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const queue = new ToastQueue();
    const first = queue.show({ title: "a", duration: 1000 });
    const second = queue.show({ title: "b", duration: 1000 });
    queue.hold(second);
    mock.timers.tick(1000);
    deepEqual(
      queue.items().map((item) => item.id),
      [second],
    );
    queue.release(second);
    mock.timers.tick(999);
    equal(queue.items().length, 1);
    mock.timers.tick(1);
    equal(queue.items().length, 0);
    equal(first, 1);
  } finally {
    mock.timers.reset();
  }
});

test("remembers what was shown, the same in a row once", () => {
  const queue = new ToastQueue();
  queue.dismiss(queue.show({ title: "Saved", duration: 0 }));
  queue.show({ title: "Failed", tone: "danger", duration: 0 });
  const again = queue.show({ title: "Failed", tone: "danger", duration: 0 });
  queue.show({ title: "Failed", duration: 0 });
  deepEqual(
    queue.past().map(({ title, tone, times }) => [title, tone, times]),
    [
      ["Failed", "info", 1],
      ["Failed", "danger", 2],
      ["Saved", "info", 1],
    ],
  );
  queue.forget(again);
  equal(queue.past().length, 2);
  for (let index = 0; index < MAX_PAST + 5; index += 1) queue.show({ title: `t${index}`, duration: 0 });
  equal(queue.past().length, MAX_PAST);
  queue.forget();
  deepEqual(queue.past(), []);
});
