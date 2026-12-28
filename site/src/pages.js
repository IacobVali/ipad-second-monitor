// Writes the page in every language into public/, from page.html and the texts in lang/.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const SITE = "https://second-screen.iacobvali.workers.dev";
const LANGUAGES = { en: "English", ro: "Română", de: "Deutsch", fr: "Français", es: "Español", it: "Italiano" };
const file = (path) => new URL(`../${path}`, import.meta.url);
const path = (code) => (code === "en" ? "/" : `/${code}/`);

// Everything a visitor reads: whole elements, links and choices of their own, and texts in attributes.
const TEXT =
  /(<(title|h1|h2|h3|p|dt|dd|figcaption|legend)\b[^>]*>)(.+?)(?=<\/\2>)|(<a (?:class="(?:button|quiet)"|href="#\w+")[^>]*>|<input[^>]*>)([^<]+)|((?:alt|aria-label|(?:name="description"|property="og:\w+") content)=")(?!https)([^"]+)/g;

function page(code) {
  let html = readFileSync(file("src/page.html"), "utf8");
  if (code !== "en") {
    // Pairs of lines: the English text and the translation.
    const lines = readFileSync(file(`lang/${code}.txt`), "utf8").split("\n").filter(Boolean);
    const texts = new Map(lines.flatMap((line, i) => (i % 2 ? [] : [[line, lines[i + 1]]])));
    const used = new Set();
    html = html.replace(TEXT, (_, open, _tag, inner, link, name, attribute, value) => {
      const text = inner ?? name ?? value;
      if (!texts.get(text)) throw new Error(`${code} has no text for: ${text}`);
      used.add(text);
      return (open ?? link ?? attribute) + texts.get(text);
    });
    const old = [...texts.keys()].filter((text) => !used.has(text));
    if (old.length) throw new Error(`${code} has texts that aren't on the page: ${old.join("; ")}`);
    html = html.replace('<html lang="en">', `<html lang="${code}">`);
  }
  const codes = Object.keys(LANGUAGES);
  const others = codes.map((c) => `<link rel="alternate" hreflang="${c}" href="${SITE}${path(c)}">\n`).join("");
  const links = codes.map((c) => `<a href="${path(c)}" lang="${c}" hreflang="${c}"${c === code ? ' aria-current="page"' : ""}>${LANGUAGES[c]}</a>`);
  return html
    .replace("<!--addresses-->", `<link rel="canonical" href="${SITE}${path(code)}">\n${others}<link rel="alternate" hreflang="x-default" href="${SITE}/">`)
    .replace("<!--languages-->", `<details class="languages"><summary>${LANGUAGES[code]}</summary><div>${links.join("")}</div></details>`);
}

export function files() {
  const codes = Object.keys(LANGUAGES);
  const urls = codes.map((c) => `  <url><loc>${SITE}${path(c)}</loc></url>\n`).join("");
  return {
    ...Object.fromEntries(codes.map((c) => [`public${path(c)}index.html`, page(c)])),
    "public/sitemap.xml": `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${urls}</urlset>\n`,
  };
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  for (const [name, text] of Object.entries(files())) {
    mkdirSync(new URL(".", file(name)), { recursive: true });
    writeFileSync(file(name), text);
  }
}
