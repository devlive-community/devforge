// The toast queue, kept outside React so any code can raise a toast.

import type { ReactNode } from "react";

export type ToastTone = "info" | "success" | "warning" | "danger";

export interface ToastInput {
  title: ReactNode;
  description?: ReactNode;
  tone?: ToastTone;
  /** Milliseconds before it goes away by itself; 0 keeps it until dismissed. */
  duration?: number;
  action?: { label: string; onClick: () => void };
}

export interface ToastItem extends ToastInput {
  id: number;
  tone: ToastTone;
  duration: number;
}

/** How many toasts show at once; older ones go first. */
export const MAX_TOASTS = 4;
const DEFAULT_DURATION = 4000;

type Listener = () => void;

export class ToastQueue {
  #items: readonly ToastItem[] = [];
  #listeners = new Set<Listener>();
  #nextId = 0;
  #timers = new Map<number, ReturnType<typeof setTimeout>>();

  readonly subscribe = (listener: Listener): (() => void) => {
    this.#listeners.add(listener);
    return () => {
      this.#listeners.delete(listener);
    };
  };

  readonly items = (): readonly ToastItem[] => this.#items;

  show(input: ToastInput): number {
    this.#nextId += 1;
    const item: ToastItem = {
      ...input,
      id: this.#nextId,
      tone: input.tone ?? "info",
      duration: input.duration ?? DEFAULT_DURATION,
    };
    const kept = [...this.#items, item];
    for (const dropped of kept.slice(0, Math.max(0, kept.length - MAX_TOASTS))) this.#clearTimer(dropped.id);
    this.#set(kept.slice(-MAX_TOASTS));
    if (item.duration > 0) {
      this.#timers.set(
        item.id,
        setTimeout(() => this.dismiss(item.id), item.duration),
      );
    }
    return item.id;
  }

  dismiss(id: number): void {
    this.#clearTimer(id);
    if (this.#items.some((item) => item.id === id)) this.#set(this.#items.filter((item) => item.id !== id));
  }

  /** Keeps a toast while the pointer rests on it. */
  hold(id: number): void {
    this.#clearTimer(id);
  }

  /** Restarts the countdown of a held toast. */
  release(id: number): void {
    const item = this.#items.find((candidate) => candidate.id === id);
    if (!item || item.duration <= 0 || this.#timers.has(id)) return;
    this.#timers.set(
      id,
      setTimeout(() => this.dismiss(id), item.duration),
    );
  }

  #clearTimer(id: number): void {
    const timer = this.#timers.get(id);
    if (timer !== undefined) clearTimeout(timer);
    this.#timers.delete(id);
  }

  #set(items: readonly ToastItem[]): void {
    this.#items = items;
    for (const listener of this.#listeners) listener();
  }
}

export const toasts = new ToastQueue();

/** Shows a toast; returns its id for `toasts.dismiss`. */
export function toast(input: ToastInput): number {
  return toasts.show(input);
}
