// The toast queue, kept outside React so any code can raise a toast.

import type { ReactNode } from "react";

export type ToastTone = "info" | "success" | "warning" | "danger";

export interface ToastInput {
  title: ReactNode;
  description?: ReactNode;
  tone?: ToastTone;
  /** Milliseconds before it goes away by itself; 0 keeps it until dismissed. */
  duration?: number;
  /**
   * What the user can do about it. `lasting` when that is still right later on, from the past
   * notifications: opening a page is, undoing the last change is not.
   */
  action?: { label: string; onClick: () => void; lasting?: boolean };
}

export interface ToastItem extends ToastInput {
  id: number;
  tone: ToastTone;
  duration: number;
}

/** A toast that was shown, for the history. */
export interface PastToast extends ToastItem {
  /** When it was shown last, in milliseconds since 1970. */
  at: number;
  /** How often it was shown in a row. */
  times: number;
}

/** How many past toasts are kept. */
export const MAX_PAST = 200;

/** How many toasts show at once; older ones go first. */
export const MAX_TOASTS = 4;
const DEFAULT_DURATION = 4000;

type Listener = () => void;

export class ToastQueue {
  #items: readonly ToastItem[] = [];
  #past: readonly PastToast[] = [];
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

  /** The toasts shown since the window opened, the newest first. */
  readonly past = (): readonly PastToast[] => this.#past;

  /** Forgets the toast `id` of the past, or all of them. */
  forget(id?: number): void {
    this.#past = id === undefined ? [] : this.#past.filter((item) => item.id !== id);
    this.#tell();
  }

  #remember(item: ToastItem): void {
    const last = this.#past[0];
    // The same again and again, as when something is retried, is one with a count.
    const again =
      last !== undefined && typeof item.title === "string" && last.title === item.title && last.description === item.description && last.tone === item.tone;
    const past = { ...item, at: Date.now(), times: again ? last.times + 1 : 1 };
    this.#past = [past, ...(again ? this.#past.slice(1) : this.#past)].slice(0, MAX_PAST);
  }

  show(input: ToastInput): number {
    this.#nextId += 1;
    const item: ToastItem = {
      ...input,
      id: this.#nextId,
      tone: input.tone ?? "info",
      duration: input.duration ?? DEFAULT_DURATION,
    };
    this.#remember(item);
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
    this.#tell();
  }

  #tell(): void {
    for (const listener of this.#listeners) listener();
  }
}

export const toasts = new ToastQueue();

/** Shows a toast; returns its id for `toasts.dismiss`. */
export function toast(input: ToastInput): number {
  return toasts.show(input);
}
