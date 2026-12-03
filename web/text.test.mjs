import assert from "node:assert/strict";
import { test } from "node:test";
import {
  closeTextEditor, openProjectNameEditor, openTextEditor, restoreText,
  showTextEditor, showTextError,
} from "./text.mjs";

function browser() {
  const fields = [];
  class Element extends EventTarget {
    children = [];
    attributes = new Map();
    append(...children) { this.children.push(...children); }
    setAttribute(name, value) { this.attributes.set(name, value); }
    setSelectionRange(start, end) { this.selection = [start, end]; }
    focus() { document.activeElement = this; }
    contains(child) {
      return this === child || this.children.some(item => item.contains(child));
    }
    remove() { fields.splice(fields.indexOf(this), 1); }
  }
  class Textarea extends Element {
    #value = "";
    get value() { return this.#value; }
    set value(value) { this.#value = value.replace(/\r\n?/g, "\n"); }
  }
  const canvas = new Element();
  globalThis.document = {
    createElement: (tag) => tag === "textarea" ? new Textarea() : new Element(),
    body: { append: (field) => fields.push(field) },
    querySelector: () => canvas,
    activeElement: canvas,
  };
  globalThis.window = new EventTarget();
  return { canvas, fields };
}

test("touch text keeps untouched line endings and saves edits", () => {
  const { canvas, fields } = browser();
  const release = (pointerId, isTrusted = true) => {
    const event = new Event("pointerup");
    Object.defineProperties(event, {
      isTrusted: { value: isTrusted },
      pointerId: { value: pointerId },
    });
    window.dispatchEvent(event);
  };
  const events = [];
  const notify = (...event) => events.push(event);
  openTextEditor("a😀\r\nb", 3, 10_000, 17n, notify);
  const [panel] = fields;
  const [fieldGroup, actions] = panel.children;
  const [field, error] = fieldGroup.children;
  assert.equal(error.attributes.get("role"), "status");
  assert.equal(field.attributes.get("aria-describedby"), error.id);
  assert.deepEqual(field.selection, [3, 3]);
  assert.equal(field.maxLength, 10_000);
  release(17, false);
  release(16);
  assert.equal(document.activeElement, canvas);
  release(17);
  assert.equal(document.activeElement, field);

  field.value = "a😀\nb\né";
  field.dispatchEvent(new Event("input"));
  const limitError = "Text exceeds the project storage budget.";
  restoreText("an older value", "also older", limitError);
  assert.equal(field.value, "a😀\nb\né");
  assert.equal(error.textContent, "");
  field.value = "oversized paste";
  field.dispatchEvent(new Event("input"));
  restoreText("oversized paste", "a😀\nb\né", limitError);
  assert.equal(field.value, "a😀\nb\né");
  assert.equal(error.textContent, limitError);
  showTextEditor(false, false);
  assert.equal(panel.hidden, true);
  canvas.focus();
  showTextEditor(true, false);
  assert.equal(panel.hidden, false);
  assert.equal(document.activeElement, canvas);
  showTextEditor(false, false);
  showTextEditor(true, true);
  assert.equal(panel.hidden, false);
  assert.equal(document.activeElement, field);
  field.value += "!";
  field.dispatchEvent(new Event("input"));
  assert.equal(error.textContent, "");
  actions.children[0].focus();
  showTextEditor(true, true);
  assert.equal(document.activeElement, actions.children[0]);
  actions.children[0].dispatchEvent(new Event("click"));
  assert.equal(closeTextEditor(), "a😀\nb\né!");
  assert.equal(document.activeElement, canvas);
  assert.deepEqual(events, [
    [0, "a😀\nb\né"], [0, "oversized paste"], [0, "a😀\nb\né!"],
    [1, ""], [3, ""],
  ]);
  assert.deepEqual(fields, []);
  release(17);
  assert.equal(document.activeElement, canvas);

  window.ontouchend = null;
  const original = "first\r\nsecond";
  openTextEditor(original, 0, 10_000, 18n, notify);
  const [touchPanel] = fields;
  const [touchField] = touchPanel.children[0].children;
  release(18);
  assert.equal(document.activeElement, canvas);
  const end = new Event("touchend");
  Object.defineProperties(end, {
    isTrusted: { value: true },
    touches: { value: [] },
  });
  canvas.dispatchEvent(end);
  assert.equal(document.activeElement, touchField);
  assert.equal(touchField.value, "first\nsecond");
  assert.equal(closeTextEditor(), original);
});

test("the phone project name field focuses and submits the latest name", () => {
  const { canvas, fields } = browser();
  window.ontouchend = null;
  const events = [];
  openProjectNameEditor("Form", (...event) => events.push(event));
  const [panel] = fields;
  const [field, error] = panel.children[0].children;
  assert.equal(document.activeElement, field);
  assert.equal(field.attributes.get("aria-label"), "Project name");
  assert.deepEqual(field.selection, [0, 4]);
  canvas.focus();
  const end = new Event("touchend");
  Object.defineProperties(end, {
    isTrusted: { value: true },
    touches: { value: [] },
  });
  canvas.dispatchEvent(end);
  assert.equal(document.activeElement, field);

  field.value = "bad/name";
  panel.children[1].children[0].dispatchEvent(new Event("click"));
  assert.deepEqual(events, [[1, "bad/name"]]);
  showTextError("Remove invalid filename characters.");
  assert.equal(error.textContent, "Remove invalid filename characters.");
  assert.equal(fields.length, 1);

  field.value = "New form";
  field.dispatchEvent(new Event("input"));
  assert.equal(error.textContent, "");
  assert.equal(events.length, 1);
  const enter = new Event("keydown", { cancelable: true });
  Object.defineProperty(enter, "key", { value: "Enter" });
  panel.dispatchEvent(enter);
  assert.equal(enter.defaultPrevented, true);
  assert.deepEqual(events.at(-1), [1, "New form"]);
  closeTextEditor();
  assert.equal(fields.length, 0);
  assert.equal(document.activeElement, canvas);
});
