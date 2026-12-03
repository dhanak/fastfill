let editor;

export function openTextEditor(value, caret, limit, finger, notify) {
  openEditor(value, notify, { caret, limit, finger });
}

export function openProjectNameEditor(value, notify) {
  // The filename limit counts Unicode characters, not UTF-16 code units.
  openEditor(value, notify, { limit: 400, rename: true });
}

function openEditor(value, notify, { caret, limit, finger, rename = false }) {
  closeTextEditor();
  const canvas = document.querySelector("#fastfill-surface canvas");
  const panel = document.createElement("div");
  panel.className = "fastfill-text-panel";
  const field = document.createElement("div");
  field.className = "fastfill-text-field";
  const error = document.createElement("div");
  error.id = "fastfill-text-error";
  error.setAttribute("role", "status");
  const input = document.createElement(rename ? "input" : "textarea");
  const label = rename ? "Project name" : "Annotation text";
  input.setAttribute("aria-label", label);
  input.setAttribute("aria-describedby", error.id);
  input.placeholder = label;
  if (rename) {
    input.autocapitalize = "none";
    input.enterKeyHint = "done";
  } else {
    input.rows = 2;
  }
  input.maxLength = limit;
  input.value = value;
  // The textarea normalizes line endings on assignment.
  const initialValue = input.value;
  input.setSelectionRange(caret ?? 0, caret ?? initialValue.length);
  const actions = document.createElement("div");
  const listeners = new AbortController();
  const options = { signal: listeners.signal };
  const accept = () => notify(1, rename ? input.value : "");
  for (const [label, action] of [
    [rename ? "Rename" : "Done", accept], ["Cancel", () => notify(2, "")],
  ]) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = label;
    button.addEventListener("click", action, options);
    actions.append(button);
  }
  input.addEventListener("input", () => {
    error.textContent = "";
    if (!rename) notify(0, input.value);
  }, options);
  panel.addEventListener("keydown", (event) => {
    if (event.isComposing) return;
    if (event.key === "Escape") {
      event.preventDefault();
      notify(2, "");
    } else if (rename && event.key === "Enter") {
      event.preventDefault();
      accept();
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
  if (rename) {
    // The menu publishes Rename on pointer release. Safari can still have a
    // touchend pending, so request focus there as well.
    input.focus({ preventScroll: true });
    if (!touchEvents) return;
  }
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

export function showTextError(message) {
  if (editor) editor.error.textContent = message;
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
