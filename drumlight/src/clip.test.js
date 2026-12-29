import assert from "node:assert/strict";
import { test } from "node:test";
import { clip, LOOKS, order } from "./clip.js";

const ask = (q) => order(new URLSearchParams(q));

test("each line becomes a scene, in every look", () => {
  for (const look of Object.keys(LOOKS)) {
    const svg = clip(ask({ script: "One\n\n Two \nThree", look }));
    assert.equal(svg.match(/class="s"/g).length, 3);
    assert.match(svg, /turn 7\.2s infinite/);
  }
});

test("words can't add to the picture's code", () => {
  const svg = clip(ask({ script: `<script>alert("x")</script> & \u0001 'y'` }));
  assert.doesNotMatch(svg, /<script|\u0001|& /);
});

test("bad orders are refused with a reason", () => {
  for (const q of [{}, { script: " \n " }, { script: "a\nb\nc\nd\ne\nf\ng" }, { script: "x".repeat(421) }, { script: "a", look: "toString" }, { script: "a", pace: "slow" }])
    assert.ok(ask(q).error, JSON.stringify(q));
});

test("the longest script still fits, and emoji stay whole", () => {
  const svg = clip(ask({ script: "🎡".repeat(100) + "x".repeat(200) }));
  assert.doesNotMatch(svg, /[\ud800-\udbff](?![\udc00-\udfff])/);
  for (const [, y] of svg.matchAll(/<tspan x="52" y="(\d+)"/g)) assert.ok(y > 200 && y < 900, y);
});
