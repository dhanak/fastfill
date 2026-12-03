import assert from "node:assert/strict";
import { test } from "node:test";
import {
  closeTextEditor, openTextEditor, restoreText, showTextEditor,
} from "./text.mjs";

test("touch text keeps untouched line endings and saves edits", () => {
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
