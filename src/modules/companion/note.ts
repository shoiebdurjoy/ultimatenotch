/**
 * To-dos in the quick note: a line starting with "[ ]" (or "- [ ]",
 * "* [x]"…) is a box to tick. The note stays plain text; ticking only
 * flips the mark on that line.
 */
const TODO = /^(\s*(?:[-*]\s*)?)\[( |x|X)\]\s?(.*)$/;

export interface NoteLine {
  /** Its line number in the note. */
  index: number;
  kind: "todo" | "text";
  done: boolean;
  text: string;
}

export function parseNote(note: string): NoteLine[] {
  return note.split("\n").map((line, index) => {
    const m = TODO.exec(line);
    return m ? { index, kind: "todo", done: m[2] !== " ", text: m[3] } : { index, kind: "text", done: false, text: line };
  });
}

export function hasTodos(note: string): boolean {
  return note.split("\n").some((line) => TODO.test(line));
}

/** The note with the to-do on line `index` ticked or unticked. */
export function toggleTodo(note: string, index: number): string {
  const lines = note.split("\n");
  const m = TODO.exec(lines[index] ?? "");
  if (!m) return note;
  const mark = m[2] === " " ? "x" : " ";
  lines[index] = `${m[1]}[${mark}]${m[3] ? ` ${m[3]}` : ""}`;
  return lines.join("\n");
}
