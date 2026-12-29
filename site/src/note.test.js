import assert from "node:assert/strict";
import { test } from "node:test";
import { note } from "./note.js";

test("people are told which address to open, and a made-up address can't add to the page", () => {
  assert.match(note("https://example.com/ro/?from=app", "$0.01"), /<a href="https:\/\/example\.com\/ro\/" [^>]*>https:\/\/example\.com\/ro\/</);
  assert.doesNotMatch(note('https://example.com/<script>alert(1)</script>"x="?"<b>', "$0.01"), /<script|<b>|"x=/);
});
