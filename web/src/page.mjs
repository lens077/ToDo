// Shared Virgo landing renderer; source text is localized in content.<lang>.mjs.
// Website redesign approved 2026-12-29. Keep release metadata, language routing,
// privacy, attribution, sponsor payment plumbing and all historical anchor links.
import { SITE } from "./site.mjs";

const esc = (s) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
const attr = (s) => esc(s).replace(/"/g, "&quot;");
const icons = {
  desktop: '<svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6"><rect x="2.5" y="3" width="19" height="14" rx="2"/><path d="M8 21h8m-4-4v4" stroke-linecap="round"/></svg>',
  mobile: '<svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6"><rect x="7" y="2" width="10" height="20" rx="2"/><path d="M10.5 19h3" stroke-linecap="round"/></svg>',
  cli: '<svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6"><rect x="2.5" y="3.5" width="19" height="17" rx="2"/><path d="m7 8 4 4-4 4m6 0h4" stroke-linecap="round" stroke-linejoin="round"/></svg>',
};
const kicker = (t) => `<p class="kicker">${esc(t)}</p>`;
const titleLines = (lines) => lines.map(esc).join("<br>");
const legacy = (id) => `<span class="legacy-anchor" id="${attr(id)}" aria-hidden="true"></span>`;
const checks = (items) => `<ul class="checklist">${items.map(x=>`<li>${esc(x)}</li>`).join("")}</ul>`;
const intro = (section, id) => `<div class="intro"><div>${kicker(section.kicker)}<h2 id="h-${id}">${esc(section.title)}</h2></div><p>${esc(section.sub)}</p></div>`;
function shot([src, alt, title, label], c, eager=false) {
  return `<figure class="screen"><div class="frame"><div class="framebar" aria-hidden="true"><i></i><i></i><i></i><span>${esc(title)}</span></div><img src="/screens/${attr(src)}" alt="${attr(alt)}" width="1280" height="860" ${eager?'fetchpriority="high"':'loading="lazy"'} decoding="async"></div><figcaption class="caption"><span>${esc(label)}</span><span>${esc(c.caption)}</span></figcaption></figure>`;
}

export function renderPage(c, { lang, cssHref, content }) {
  const alternates = Object.entries(content)
    .map(([l, lc]) => `<link rel="alternate" hreflang="${lc.hreflang}" href="${SITE.origin}/${l}/">`).join("\n");
  const switcher = Object.entries(content).filter(([l]) => l !== lang)
    .map(([l, lc]) => `<a class="lang" href="/${l}/" hreflang="${lc.hreflang}" lang="${lc.htmlLang}" data-lang="${l}" aria-label="${attr(lc.ui.readIn)}" data-umami-event="lang_switch" data-umami-event-to="${l}">${esc(lc.langName)}</a>`).join("");
  const cards = c.get.cards.map(([name,arch,desc,label,key,icon]) => `<article class="platform"><div class="platform-head">${icons[icon]}<div><h3>${esc(name)}</h3><small>${esc(arch)}</small></div></div><p>${esc(desc)}</p><a class="download" data-umami-event="download" data-umami-event-from="${attr(key)}" href="${attr(c.downloads[key])}" rel="noopener">${esc(label)} <span aria-hidden="true">↓</span></a></article>`).join("");
  const tierItems = c.pricing.tiers.map((t, i) => {
    const amount = SITE.sponsor?.tiers[i];
    return `<li><button class="tier" type="button"${amount ? ` data-sponsor-amount="${amount}"` : ""}>${esc(t)}</button></li>`;
  }).join("");
  const f = SITE.filing;
  return `<!doctype html>
<html lang="${c.htmlLang}" data-scene="${SITE.scene}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>${esc(c.meta.title)}</title>
<meta name="description" content="${attr(c.meta.description)}">
<link rel="canonical" href="${SITE.origin}/${lang}/">
${alternates}
<link rel="alternate" hreflang="x-default" href="${SITE.origin}/">
<meta property="og:type" content="website">
<meta property="og:site_name" content="${attr(c.brand.kicker)}">
<meta property="og:title" content="${attr(c.meta.title)}">
<meta property="og:description" content="${attr(c.meta.description)}">
<meta property="og:url" content="${SITE.origin}/${lang}/">
<meta property="og:locale" content="${c.ogLocale}">
<meta property="og:image" content="${SITE.origin}/favicon-512.png">
<meta name="theme-color" content="${SITE.themeColor}">
<link rel="icon" href="/favicon.ico" type="image/x-icon" sizes="16x16 32x32 48x48">
<link rel="icon" href="/favicon.png" type="image/png" sizes="16x16">
<link rel="icon" href="/favicon-light.png" type="image/png" sizes="16x16" media="(prefers-color-scheme: light)">
<link rel="icon" href="/favicon-dark.png" type="image/png" sizes="16x16" media="(prefers-color-scheme: dark)">
<link rel="apple-touch-icon" href="/apple-touch-icon.png" sizes="180x180">
<link rel="stylesheet" href="${cssHref}">
<script defer src="${SITE.umami.src}" data-website-id="${SITE.umami.websiteId}" data-domains="${SITE.umami.domains}" data-exclude-search="true"></script>
<meta name="sponsor-api" content="${attr(SITE.sponsor?.api ?? "")}">
<script defer src="/sponsor.js"></script>
<script>document.addEventListener("click",function(e){var a=e.target.closest&&e.target.closest("[data-lang]");if(a)try{localStorage.setItem("sumery.lang",a.getAttribute("data-lang"))}catch(_){}});</script>
</head>
<body>
<a href="#main" class="skip">${esc(c.ui.skip)}</a>
<div class="shell"><header class="nav">
   <a href="/${lang}/" class="brand" aria-label="${attr(c.ui.home)}"><picture><source srcset="/brand-mark-dark.png" media="(prefers-color-scheme: dark)"><img class="logo" src="/brand-mark-light.png" alt="" width="42" height="42"></picture><span><small>${esc(c.brand.kicker)}</small>${esc(c.brand.name)}</span></a>
   <nav class="links" aria-label="${attr(c.ui.nav)}">${c.nav.map(([href,label],i)=>`<a href="${attr(href)}"${i===3?' class="pill"':""}>${esc(label)}</a>`).join("")}${switcher}</nav>
</header>
<main id="main">
<section class="hero" aria-labelledby="h-hero">
  <div>${kicker(c.brand.sub)}<h1 id="h-hero">${esc(c.hero.title[0])}<br>${esc(c.hero.title[1])}<em>${esc(c.hero.title[2])}</em></h1>
   <p class="lead">${esc(c.hero.lede)}</p><div class="actions">
    <a class="btn primary" href="#download">${esc(c.hero.actions[0])} <span aria-hidden="true">↓</span></a>
    <a class="btn" href="#tasks">${esc(c.hero.actions[1])} <span aria-hidden="true">↘</span></a>
   </div><p class="subtext">${titleLines(c.hero.fine)}</p>
  </div>${shot(c.hero.shot,c,true)}
</section>
${legacy("how")}<section id="tasks" class="section" aria-labelledby="h-tasks">
  ${intro(c.tasks,"tasks")}<div class="three">${c.tasks.steps.map(([name,desc],i)=>`<article class="step"><span class="n" aria-hidden="true">${String(i+1).padStart(2,"0")}</span><h3>${esc(name)}</h3><p>${esc(desc)}</p></article>`).join("")}</div>
</section>
${legacy("views")}<section id="reading" class="section" aria-labelledby="h-reading">
  <div class="split reverse"><div class="copy">${kicker(c.reading.kicker)}<h2 id="h-reading">${titleLines(c.reading.title)}</h2><p>${esc(c.reading.body)}</p>${checks(c.reading.checks)}</div>
    <div class="read-stack">${shot(c.reading.shot,c)}<div class="mini-screen"><img src="/screens/inbox-list.jpg" alt="${attr(c.reading.miniAlt)}" width="1280" height="860" loading="lazy" decoding="async"></div></div>
  </div>
</section>
<section id="intelligence" class="section" aria-labelledby="h-intelligence">
  <div class="dark-panel"><div>${kicker(c.intelligence.kicker)}<span class="badge">${esc(c.intelligence.badge)}</span><h2 id="h-intelligence">${titleLines(c.intelligence.title)}</h2><p>${esc(c.intelligence.body)}</p>${checks(c.intelligence.checks)}</div>${shot(c.intelligence.shot,c)}</div>
</section>
${legacy("bounds")}<section id="trust" class="section" aria-labelledby="h-trust">
  ${intro(c.trust,"trust")}<div class="trust">${c.trust.items.map(([name,desc])=>`<article><h3>${esc(name)}</h3><p>${esc(desc)}</p></article>`).join("")}</div>
</section>
${legacy("free")}<section id="pricing" class="section" aria-labelledby="h-pricing">
  <div class="pricing"><div>${kicker(c.pricing.kicker)}<h2 id="h-pricing">${esc(c.pricing.title)}</h2><p>${esc(c.pricing.body)}</p></div>
    <div class="price"><b>¥0</b><small>${esc(c.pricing.personal)}</small><hr><b>¥299</b><small>${esc(c.pricing.company)}</small><p><a href="mailto:${attr(f.email)}">${esc(c.pricing.contact)}</a></p></div>
  </div>
  <details class="sponsor"><summary>${esc(c.pricing.sponsorTitle)}</summary><p>${esc(c.pricing.sponsorBody)}</p><ul class="tiers">${tierItems}</ul><p>${esc(c.pricing.channels)}</p><p role="status" class="sponsor-msg" data-sponsor-msg hidden></p></details>
</section>
${legacy("get")}<section id="download" class="section" aria-labelledby="h-download">
  ${intro(c.get,"download")}<div class="platforms">${cards}</div>
  <div class="release-info"><a href="${attr(c.downloads.sums)}" rel="noopener">${esc(c.get.sums[0])}</a><a href="${attr(c.downloads.androidSums)}" rel="noopener">${esc(c.get.sums[1])}</a><span>· ${esc(c.get.linux)}</span><a href="${attr(c.mailto)}">${esc(c.get.help)}</a></div>
  <details><summary>${esc(c.get.summary)}</summary>${c.get.details.map(x=>`<p>${esc(x)}</p>`).join("")}</details>
</section>
</main>
<footer class="footer">
  <div>${esc(c.footer.sub)}</div><div><a href="/privacy/${lang}/">${esc(c.privacy.title)}</a> · <a href="#trust">${esc(c.footer.links[0])}</a> · <a href="#pricing">${esc(c.footer.links[1])}</a> · <a href="#main">${esc(c.footer.links[2])}</a></div>
  <p class="footer-note">${esc(c.footer.note)}<br>${f.owner} · <a href="${attr(f.icp.href)}" rel="noopener noreferrer" target="_blank">${esc(f.icp.text)}</a> · <a href="${attr(f.police.href)}" rel="noopener noreferrer" target="_blank">${esc(f.police.text)}</a> · <a href="mailto:${attr(f.email)}">${esc(f.email)}</a></p>
</footer></div>
<script>if(new URLSearchParams(location.search).has("sponsor")){document.querySelector("details.sponsor").open=true}</script>
</body>
</html>
`;
}

/**
 * privacy page: a small standalone page linked from the footer. Rendered per
 * language by build.mjs into privacy/<lang>/index.html.
 */
export function renderPrivacy(c, { lang, cssHref }) {
  return `<!doctype html>
<html lang="${c.htmlLang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>${esc(c.privacy.title)} · ${esc(c.brand.name)}</title>
<meta name="robots" content="noindex">
<link rel="icon" href="/favicon.ico" type="image/x-icon" sizes="16x16 32x32 48x48">
<link rel="icon" href="/favicon.png" type="image/png" sizes="16x16">
<link rel="icon" href="/favicon-light.png" type="image/png" sizes="16x16" media="(prefers-color-scheme: light)">
<link rel="icon" href="/favicon-dark.png" type="image/png" sizes="16x16" media="(prefers-color-scheme: dark)">
<link rel="stylesheet" href="${cssHref}">
</head>
<body>
<main id="main" class="privacy-page">
  <h1>${esc(c.privacy.title)}</h1>
  <p class="privacy-updated">${esc(c.privacy.updated)}</p>
  ${c.privacy.body.map((p) => `<p>${p}</p>`).join("")}
  <p><a class="btn btn-text" href="/${lang}/">← ${esc(c.ui.home)}</a></p>
</main>
</body>
</html>
`;
}

/**
 * dist/index.html: send the reader to the language they asked for. An explicit
 * choice (the switch in the header) wins; otherwise the first zh or en entry in
 * navigator.languages; otherwise English. Without JavaScript the page is a
 * plain chooser.
 */
export function renderRouter(content) {
  const langs = Object.keys(content);
  const links = Object.entries(content)
    .map(([l, c]) => `<a href="/${l}/" hreflang="${c.hreflang}" lang="${c.htmlLang}" data-lang="${l}">${c.langName}</a>`)
    .join(" · ");
  const alternates = Object.entries(content)
    .map(([l, c]) => `<link rel="alternate" hreflang="${c.hreflang}" href="${SITE.origin}/${l}/">`)
    .join("\n");
  return `<!doctype html>
<html lang="en" data-scene="${SITE.scene}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>${esc(content.en.brand.kicker)}</title>
<link rel="canonical" href="${SITE.origin}/">
${alternates}
<link rel="alternate" hreflang="x-default" href="${SITE.origin}/">
<link rel="icon" href="/favicon.ico" type="image/x-icon" sizes="16x16 32x32 48x48">
<link rel="icon" href="/favicon.png" type="image/png" sizes="16x16">
<link rel="icon" href="/favicon-light.png" type="image/png" sizes="16x16" media="(prefers-color-scheme: light)">
<link rel="icon" href="/favicon-dark.png" type="image/png" sizes="16x16" media="(prefers-color-scheme: dark)">
<meta name="theme-color" content="${SITE.themeColor}">
<script>
(function () {
  var langs = ${JSON.stringify(langs)}, pick = null;
  try { pick = localStorage.getItem("sumery.lang"); } catch (e) {}
  if (langs.indexOf(pick) < 0) {
    pick = "en";
    var prefs = navigator.languages && navigator.languages.length ? navigator.languages : [navigator.language || ""];
    for (var i = 0; i < prefs.length; i++) {
      var p = String(prefs[i]).toLowerCase().split("-")[0];
      if (langs.indexOf(p) >= 0) { pick = p; break; }
    }
  }
  location.replace("/" + pick + "/" + location.search + location.hash);
})();
</script>
<style>body{margin:0;min-height:100vh;display:grid;place-items:center;font:16px/1.6 -apple-system,BlinkMacSystemFont,"Segoe UI","PingFang SC",sans-serif;background:#f7efe4;color:#2a2740}html[data-scene=night] body{background:#0a0c1a;color:#fffbf3}a{color:inherit}</style>
</head>
<body>
<p>${links}</p>
</body>
</html>
`;
}
