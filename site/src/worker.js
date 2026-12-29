// The page itself is in public/. People read it for free; bots and AIs pay a fee for it through x402.
import { HTTPFacilitatorClient } from "@x402/core/server";
import { ExactEvmScheme } from "@x402/evm/exact/server";
import { paymentMiddleware, x402ResourceServer } from "@x402/hono";
import { Hono } from "hono";
import { mustPay } from "./bots.js";
import { note } from "./note.js";

const app = new Hono();

// Before the fee, so nobody pays for being sent on.
app.get("/:language{[a-z][a-z]}", (c) => c.redirect(c.req.path + "/", 301));

app.use("*", (c, next) => {
  // The fee is for a page, not again for each picture on it, nor for the files that tell bots what is here.
  if (!mustPay(c.req.raw.headers) || /\.(css|webp|txt|xml)$/.test(c.req.path)) return next();
  const { NETWORK: network, PAY_TO: payTo, FACILITATOR: url, PRICE: price } = c.env;
  if (!/^0x[0-9a-fA-F]{40}$/.test(payTo)) {
    return c.json({ error: "Bots pay for this page, and payments aren't set up yet." }, 503);
  }
  const fee = {
    accepts: [{ scheme: "exact", price, network, payTo }],
    description: "One page of the Second Screen website. Free for people; bots and AI agents pay this fee.",
    customPaywallHtml: note(c.req.url, price),
    unpaidResponseBody: () => ({
      contentType: "application/json",
      body: { error: "Payment required", price, how: "Pay with x402 (https://www.x402.org), then ask again." },
    }),
  };
  // Made anew each time: Workers don't share connections between requests.
  const server = new x402ResourceServer(new HTTPFacilitatorClient({ url })).register(network, new ExactEvmScheme());
  return paymentMiddleware({ "/*": fee }, server)(c, next);
});

app.get("/support", (c) =>
  c.env.SUPPORT_URL ? c.redirect(c.env.SUPPORT_URL) : c.text("Card payments aren't set up yet.", 503),
);

// Reached by people, and by bots whose payment was verified; the money moves when this answer is ready.
app.get("*", (c) => c.env.ASSETS.fetch(c.req.raw));

export default app;
