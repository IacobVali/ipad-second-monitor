/// What a person sees who lands on the bots' payment page, as in an AI app's built-in browser.
export function note(address, price) {
  const { origin, pathname } = new URL(address); // Comes out percent-encoded, so it is safe in the page.
  const link = origin + pathname;
  return `<!DOCTYPE html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width">
<meta name="robots" content="noindex">
<title>Open this page in your own browser</title>
<link rel="stylesheet" href="/style.css">
<main><section style="max-width: 40rem; padding: 12vh 0">
<h1 style="font-size: clamp(2rem, 5vw, 2.8rem)">Are you a person? This page is free for you.</h1>
<p class="lead">You seem to be in an AI app's built-in browser, and AIs pay to read this page. Open it in your own browser, like Chrome, Edge, Firefox or Safari, and there is nothing to pay.</p>
<p>Open this link in your browser, or copy it there:</p>
<p style="margin: 10px 0 30px; padding: 14px 18px; background: var(--card); border: 1px solid var(--line); border-radius: 10px; font-weight: 600; overflow-wrap: anywhere"><a href="${link}" target="_blank" rel="noopener">${link}</a></p>
<p style="color: var(--soft); font-size: .9rem">Bots and AI agents: this page costs ${price}, paid with <a href="https://www.x402.org">x402</a>. The details are in this answer's PAYMENT-REQUIRED header.</p>
</section></main>
</html>
`;
}
