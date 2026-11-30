import { test } from "node:test";
import assert from "node:assert/strict";
import { pretty, step } from "./hotkey-record.ts";

const key = (code: string, k = "", m: Partial<Record<"ctrlKey" | "altKey" | "shiftKey" | "metaKey", boolean>> = {}) => ({
  code,
  key: k,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  metaKey: false,
  ...m,
});

test("Mac: fn/globe, Caps Lock and modifiers alone keep recording (fn used to be refused)", () => {
  assert.equal(step(key("Fn", "Fn"), true).kind, "wait");
  assert.equal(step(key("CapsLock", "CapsLock"), true).kind, "wait");
  assert.deepEqual(step(key("MetaLeft", "Meta", { metaKey: true }), true), { kind: "wait", text: "Cmd + …" });
});

test("a plain key asks for a modifier but keeps recording", () => {
  assert.deepEqual(step(key("KeyS", "s"), true), { kind: "wait", text: "Hold Cmd, Control or Option too" });
  assert.equal(step(key("KeyS", "s"), false).kind, "wait");
});

test("Cmd+Shift+2 on a Mac commits as Super+Shift+Digit2", () => {
  assert.deepEqual(step(key("Digit2", "@", { metaKey: true, shiftKey: true }), true), { kind: "commit", accel: "Shift+Super+Digit2" });
  assert.deepEqual(step(key("KeyS", "ß", { altKey: true }), true), { kind: "commit", accel: "Alt+KeyS" }); // Option types ß
});

test("PrtSc and F-keys work alone; Esc cancels", () => {
  assert.deepEqual(step(key("F9", "F9"), false), { kind: "commit", accel: "F9" });
  assert.deepEqual(step(key("PrintScreen", "PrintScreen"), false), { kind: "commit", accel: "PrintScreen" });
  assert.deepEqual(step(key("Escape", "Escape"), true), { kind: "cancel" });
});

test("labels use Mac key names on a Mac", () => {
  assert.equal(pretty("Super+Shift+Digit2", true), "Cmd + Shift + 2");
  assert.equal(pretty("Ctrl+Alt+KeyS", true), "Control + Option + S");
  assert.equal(pretty("Super+Shift+Digit2", false), "Win + Shift + 2");
  assert.equal(pretty("Ctrl+PrintScreen", false), "Ctrl + PrtSc");
});
