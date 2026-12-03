let editor;

export function openTextEditor(value, caret, limit, finger, notify) {
  closeTextEditor();
  const canvas = document.querySelector("#fastfill-surface canvas");
  const panel = document.createElement("div");
  panel.className = "fastfill-text-panel";
  const field = document.createElement("div");
  field.className = "fastfill-text-field";
  const error = document.createElement("div");
  error.id = "fastfill-text-error";
  error.setAttribute("role", "status");
  const input = document.createElement("textarea");
  input.setAttribute("aria-label", "Annotation text");
  input.setAttribute("aria-describedby", error.id);
  input.placeholder = "Annotation text";
  input.rows = 2;
  input.maxLength = limit;
  input.value = value;
  // The textarea normalizes line endings on assignment.
  const initialValue = input.value;
  input.setSelectionRange(caret, caret);
  const actions = document.createElement("div");
  const listeners = new AbortController();
  const options = { signal: listeners.signal };
  for (const [label, kind] of [["Done", 1], ["Cancel", 2]]) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = label;
    button.addEventListener("click", () => notify(kind, ""), options);
    actions.append(button);
  }
  input.addEventListener("input", () => {
    error.textContent = "";
    notify(0, input.value);
  }, options);
  panel.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && !event.isComposing) {
      event.preventDefault();
      notify(2, "");
    }
  }, options);
  field.append(input, error);
  panel.append(field, actions);
  document.body.append(panel);
  editor = {
    canvas, panel, input, error, listeners, notify,
    originalValue: value, initialValue,
  };

  // Focus within the real touch gesture so Safari can open its keyboard.
  const touchEvents = canvas && "ontouchend" in window;
  const target = touchEvents ? canvas : window;
  const release = touchEvents ? "touchend" : "pointerup";
  function focusOnRelease(event) {
    const finished = touchEvents
      ? event.touches.length === 0
      : event.pointerId === Number(finger);
    if (!event.isTrusted || !finished) return;
    target.removeEventListener(release, focusOnRelease, true);
    if (!panel.hidden) input.focus({ preventScroll: true });
  }
  target.addEventListener(release, focusOnRelease, {
    ...options, capture: true,
  });
}

export function restoreText(rejected, previous, message) {
  if (editor?.input.value === rejected) {
    editor.input.value = previous;
    editor.error.textContent = message;
  }
}

export function showTextEditor(visible, restoreFocus) {
  if (!editor) return;
  const wasHidden = editor.panel.hidden;
  editor.panel.hidden = !visible;
  if (visible && wasHidden && restoreFocus) {
    editor.input.focus({ preventScroll: true });
  }
}

export function closeTextEditor() {
  if (!editor) return "";
  const {
    canvas, panel, input, listeners, notify, originalValue, initialValue,
  } = editor;
  const draft = input.value;
  const hadFocus = panel.contains(document.activeElement);
  editor = undefined;
  listeners.abort();
  panel.remove();
  notify(3, "");
  if (hadFocus) canvas?.focus({ preventScroll: true });
  return draft === initialValue ? originalValue : draft;
}
