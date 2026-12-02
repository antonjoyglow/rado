import type { Bucket, Change, TefterView, TodoView } from "./api";
import { h } from "./dom";

const BUCKETS: readonly { key: Bucket; label: string }[] = [
  { key: "today", label: "Today" },
  { key: "tomorrow", label: "Tomorrow" },
  { key: "later", label: "Later" },
];

/** "from Mon" within the last week, else "from 24 Nov", for an open item carried over to today. */
export function carriedLabel(from: string, today: string): string {
  const day = new Date(`${from}T00:00`);
  const days = Math.round((new Date(`${today}T00:00`).getTime() - day.getTime()) / 86_400_000);
  const name = day.toLocaleDateString("en-GB", days < 7 ? { weekday: "short" } : { day: "numeric", month: "short" });
  return `from ${name}`;
}

/** The laptop's date as Rado writes it, 2026-12-02. */
export function localDate(now = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

/** Open to-dos under Today: the tab's count. */
export const openToday = (view: TefterView) => view.today.filter((t) => !t.done).length;

/**
 * Shows `value` in a to-do's field, unless the user has changed the field since it was last drawn: their typing or
 * dictation survives a snapshot until they leave the field, which saves it. A space being typed counts as a change.
 */
function draw(input: HTMLInputElement, value: string): void {
  const typing = document.activeElement === input && input.value.trim() === value;
  const changed = input.dataset.drawn !== undefined && input.value !== input.dataset.drawn && input.value.trim() !== value;
  if (!changed && !typing) input.value = value;
  input.dataset.drawn = value;
}

type Row = { li: HTMLLIElement; update: (todo: TodoView, bucket: Bucket, today: string) => void };

/**
 * TefterInk's panel: an add row, then Today, Tomorrow and Later. `change` resolves true once Rado took the change.
 * Rows are kept by id and updated in place, so a snapshot never takes away the button under the pointer.
 */
export function tefterPanel(change: (c: Change) => Promise<boolean>): { el: HTMLElement; render: (view: TefterView) => void } {
  const text = h("input", { type: "text", className: "tefter-text", ariaLabel: "New to-do", placeholder: "Add a to-do (Win+H to dictate)" });
  const note = h("input", { type: "text", className: "tefter-note", ariaLabel: "Note", placeholder: "Note" });
  let adding = false;
  const add = async (bucket: Bucket) => {
    // A second Enter before Rado answers would add the same to-do twice.
    if (adding) return;
    adding = true;
    const sent = [text.value, note.value];
    const ok = await change({ kind: "add", text: sent[0], note: sent[1], bucket });
    adding = false;
    // Only what was sent clears: dictation that landed meanwhile stays, and so does focus put elsewhere.
    if (ok && text.value === sent[0]) text.value = "";
    if (ok && note.value === sent[1]) note.value = "";
    if (document.activeElement === document.body || form.contains(document.activeElement)) text.focus();
  };
  const form = h("form", { className: "tefter-add", onsubmit: (e: SubmitEvent) => { e.preventDefault(); void add("today"); } },
    text,
    note,
    h("div", { className: "tefter-days" }, ...BUCKETS.map((b) =>
      h("button", { type: b.key === "today" ? "submit" : "button", title: `Add to ${b.label}`, onclick: b.key === "today" ? null : () => void add(b.key) }, b.label))),
  );
  const problem = h("p", { className: "tefter-problem", hidden: true });
  const sections = BUCKETS.map((b) => {
    const count = h("span", { className: "n" });
    const empty = h("p", { className: "empty" }, "Nothing planned.");
    const list = h("ul");
    const el = h("section", { className: "tefter-day", ariaLabel: b.label }, h("h2", {}, b.label, count), empty, list);
    return { bucket: b.key, count, empty, list, el };
  });
  const el = h("div", { className: "tefter" }, form, problem, h("div", { className: "tefter-lists" }, ...sections.map((s) => s.el)));

  const row = (): Row => {
    let todo: TodoView;
    const check = h("input", { type: "checkbox", onchange: () => void change({ kind: "done", id: todo.id, done: check.checked }) });
    const title = h("input", { type: "text", className: "tefter-title", ariaLabel: "To-do" });
    const memo = h("input", { type: "text", className: "tefter-memo", placeholder: "Note" });
    const edit = () => {
      if (title.value.trim() === todo.text && memo.value.trim() === todo.note) return;
      // Refused (an emptied title, say): back to what Rado has.
      void change({ kind: "edit", id: todo.id, text: title.value, note: memo.value }).then((ok) => {
        if (ok) return;
        // The title is what a refusal is about; a note being typed meanwhile stays.
        title.value = todo.text;
        if (document.activeElement !== memo) memo.value = todo.note;
      });
    };
    title.onchange = edit;
    memo.onchange = edit;
    const from = h("span", { className: "tefter-from" });
    // A double-click's second click could land on the row that moved up under the pointer.
    const once = (act: () => void) => (e: MouseEvent) => { if (e.detail <= 1) act(); };
    const moves = BUCKETS.map((b) =>
      h("button", { type: "button", className: "tefter-move", title: `Move to ${b.label}`, onclick: once(() => void change({ kind: "move", id: todo.id, bucket: b.key })) }, b.label));
    const remove = h("button", { type: "button", className: "icon", title: "Delete", onclick: once(() => void change({ kind: "delete", id: todo.id })) }, "✕");
    const li = h("li", { className: "tefter-item" }, check, h("div", { className: "tefter-fields" }, title, memo), ...moves, remove);
    const update = (next: TodoView, bucket: Bucket, today: string) => {
      todo = next;
      li.dataset.done = String(next.done);
      check.checked = next.done;
      check.ariaLabel = `Done: ${next.text}`;
      draw(title, next.text);
      draw(memo, next.note);
      memo.ariaLabel = `Note for ${next.text}`;
      remove.ariaLabel = `Delete ${next.text}`;
      const label = next.carriedFrom && !next.done ? carriedLabel(next.carriedFrom, today) : "";
      from.textContent = label;
      if (!label) from.remove();
      else if (!from.isConnected) li.insertBefore(from, moves[0]);
      moves.forEach((m, i) => { m.hidden = BUCKETS[i].key === bucket; });
    };
    return { li, update };
  };
  const rows = new Map<string, Row>();

  const render = (view: TefterView) => {
    problem.hidden = !view.problem;
    problem.textContent = view.problem ?? "";
    const shown = new Set<string>();
    for (const s of sections) {
      const todos = view[s.bucket];
      const done = todos.filter((t) => t.done).length;
      s.count.textContent = todos.length === 0 ? "" : s.bucket === "today" ? `${done} of ${todos.length} done` : String(todos.length);
      s.empty.hidden = todos.length > 0;
      const lis = todos.map((t) => {
        shown.add(t.id);
        let r = rows.get(t.id);
        if (!r) rows.set(t.id, (r = row()));
        r.update(t, s.bucket, view.date);
        return r.li;
      });
      // Gone rows first, then moved only where the order differs, so a row that stays put keeps its focus and the
      // press on it.
      for (const li of [...s.list.children]) if (!lis.includes(li as HTMLLIElement)) li.remove();
      lis.forEach((li, i) => { if (s.list.children[i] !== li) s.list.insertBefore(li, s.list.children[i] ?? null); });
    }
    for (const id of [...rows.keys()]) if (!shown.has(id)) rows.delete(id);
  };
  return { el, render };
}
