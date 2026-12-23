// Search engines and link previews get in free: they are how people find the page.
const FREE = /googlebot|bingbot|duckduckbot|applebot(?!-extended)|discordbot|twitterbot|facebookexternalhit|slackbot|whatsapp|telegrambot|linkedinbot/i;
// Cubot makes phones.
const BOTS =
  /(?<!cu)bot\b|crawl|spider|scrap|slurp|gpt|openai|claude|anthropic|perplexity|gemini|google-extended|applebot-extended|bytespider|ccbot|cohere|mistral|meta-external|amazonbot|diffbot|\bai\b|agent\/|headless|phantom|puppeteer|playwright|selenium|curl|wget|python|aiohttp|httpx|node|undici|axios|go-http|okhttp|java\/|ruby|perl|php|libwww|postman/i;

/// shortcut: believes what a program calls itself, use Cloudflare's bot detection if many pretend to be browsers.
export function mustPay(headers) {
  // Agents that sign their requests say so here, and programs that pay are programs.
  if (headers.has("signature-agent") || headers.has("payment-signature")) return true;
  const name = headers.get("user-agent") ?? "";
  if (FREE.test(name)) return false;
  return !name.startsWith("Mozilla/") || BOTS.test(name);
}
