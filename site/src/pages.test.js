import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { files } from "./pages.js";

test("the pages in public/ are the newest, in every language", () => {
  const all = files();
  assert.equal(Object.keys(all).length, 7);
  for (const [name, text] of Object.entries(all)) {
    assert.equal(readFileSync(new URL(`../${name}`, import.meta.url), "utf8"), text, `${name}: run npm run build`);
  }
  assert.match(all["public/ro/index.html"], /<html lang="ro">[^]*rel="canonical" href="[^"]*\/ro\/"/);
});
