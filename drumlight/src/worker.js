// The page itself is in public/, and is free for people. Bots pay through x402 for the page, or for a clip.
import { HTTPFacilitatorClient } from "@x402/core/server";
import { ExactEvmScheme } from "@x402/evm/exact/server";
import { paymentMiddleware, x402ResourceServer } from "@x402/hono";
import { Hono } from "hono";
// One list of who pays, for this page and Second Screen's.
import { mustPay } from "../../site/src/bots.js";
import { clip, order } from "./clip.js";

const app = new Hono();

const paywall = (price) => `<!DOCTYPE html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><meta name="robots" content="noindex">
<title>Drumlight is free for people</title>
<body style="margin:0;padding:12vh 24px;background:#f6b930;color:#221a45;font:18px/1.6 system-ui,sans-serif"><main style="max-width:38rem;margin:auto">
<h1 style="line-height:1.1">Are you a person? Drumlight is free for you.</h1>
<p>You seem to be in an AI app's built-in browser, and AIs pay here. Open <a href="/" target="_blank" rel="noopener">Drumlight</a> in Chrome, Edge, Firefox or Safari and there is nothing to pay.</p>
<p>Bots and AI agents: this costs ${price}, paid with <a href="https://www.x402.org">x402</a>. See <a href="/llms.txt">/llms.txt</a>.</p></main></body></html>`;

// Before the fee, so nobody pays for a mistake.
app.get("/api/clip", (c, next) => {
  const { error } = order(new URL(c.req.url).searchParams);
  return error ? c.json({ error }, 400) : next();
});

app.use("*", (c, next) => {
  const isClip = c.req.path === "/api/clip";
  if (!isClip && (!mustPay(c.req.raw.headers) || c.req.path.endsWith(".txt"))) return next();
  const { NETWORK: network, PAY_TO: payTo, FACILITATOR: url, PRICE: price } = c.env;
  const fee = {
    accepts: [{ scheme: "exact", price, network, payTo }],
    description: isClip
      ? "One animated vertical clip (SVG) made from your script."
      : "The Drumlight page. Free for people; bots and AI agents pay this fee.",
    customPaywallHtml: paywall(price),
    unpaidResponseBody: () => ({
      contentType: "application/json",
      body: { error: "Payment required", price, how: "Pay with x402 (https://www.x402.org), then ask again. See /llms.txt." },
    }),
  };
  // Made anew each time: Workers don't share connections between requests.
  const server = new x402ResourceServer(new HTTPFacilitatorClient({ url })).register(network, new ExactEvmScheme());
  return paymentMiddleware({ "/*": fee }, server)(c, next);
});

app.get("/api/clip", (c) => c.body(clip(order(new URL(c.req.url).searchParams)), 200, {
  "content-type": "image/svg+xml; charset=utf-8",
  "content-security-policy": "default-src 'none'; style-src 'unsafe-inline'",
}));

app.get("*", (c) => c.env.ASSETS.fetch(c.req.raw));

export default app;
