export type ToastKind = "info" | "error";

export type Toast = { id: number; message: string; kind: ToastKind };

class ToastManager {
  items = $state<Toast[]>([]);
  #next = 0;
  #timers = new Map<number, ReturnType<typeof setTimeout>>();

  /** Shows a toast for `timeout` ms; 0 keeps it until dismissed. */
  show(message: string, kind: ToastKind = "info", timeout = 3800): number {
    const id = ++this.#next;
    this.items.push({ id, message, kind });
    this.#arm(id, timeout);
    return id;
  }

  /** Replaces the text of a running toast (progress updates) and resets its timer. */
  update(id: number, message: string, kind: ToastKind = "info", timeout = 3800) {
    const item = this.items.find((toast) => toast.id === id);
    if (!item) return;
    item.message = message;
    item.kind = kind;
    this.#arm(id, timeout);
  }

  #arm(id: number, timeout: number) {
    const timer = this.#timers.get(id);
    if (timer !== undefined) clearTimeout(timer);
    this.#timers.delete(id);
    if (timeout > 0) this.#timers.set(id, setTimeout(() => this.dismiss(id), timeout));
  }

  success(message: string): number {
    return this.show(message);
  }

  error(message: string): number {
    return this.show(message, "error");
  }

  dismiss(id?: number) {
    if (id === undefined) {
      for (const timer of this.#timers.values()) clearTimeout(timer);
      this.#timers.clear();
      this.items = [];
      return;
    }
    const timer = this.#timers.get(id);
    if (timer !== undefined) clearTimeout(timer);
    this.#timers.delete(id);
    this.items = this.items.filter((toast) => toast.id !== id);
  }
}

export const toast = new ToastManager();
