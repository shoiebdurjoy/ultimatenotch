/** The to-do list, kept in this app's own storage (never sent anywhere). */
export interface Todo {
  id: number;
  text: string;
  done: boolean;
}

const KEY = "widgets.todos";

export function loadTodos(): Todo[] {
  try {
    const raw = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    return Array.isArray(raw) ? raw.filter((t) => t && typeof t.text === "string").slice(0, 30) : [];
  } catch {
    return [];
  }
}

export function saveTodos(todos: Todo[]): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(todos));
  } catch {
    /* storage full or blocked: the list lives for the session */
  }
}
