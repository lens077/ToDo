import { SITE } from "./site.mjs";
const esc = (s) => String(s).replace(/&/g,"&amp;").replace(/</g,"&lt;").replace(/>/g,"&gt;");
const attr = (s) => esc(s).replace(/"/g,"&quot;");
const legacy = (id) => `<span class="legacy-anchor" id="${id}" aria-hidden="true"></span>`;
const icons=['<svg viewBox="0 0 24 24" fill="none" stroke-width="1.8"><path d="M4 6h16v12H4zM8 12h8m-4-3v6"/></svg>','<svg viewBox="0 0 24 24" fill="none" stroke-width="1.8"><path d="M3 6h7l2 2h9v12H3z"/></svg>','<svg viewBox="0 0 24 24" fill="none" stroke-width="1.8"><path d="M5 3h14v18H5zM8 7h8m-8 4h8m-8 4h5"/></svg>'];
export function renderPage(c,{lang,cssHref,previewHref,content}){
 const x=c.r01, f=SITE.filing;
 const alternates=Object.entries(content).map(([l,v])=>`<link rel="alternate" hreflang="${v.hreflang}" href="${SITE.origin}/${l}/">`).join("\n");
 const switcher=Object.entries(content).filter(([l])=>l!==lang).map(([l,v])=>`<a class="lang" href="/${l}/" hreflang="${v.hreflang}" lang="${v.htmlLang}" data-lang="${l}">${esc(v.langName)}</a>`).join("");
 const rows=['app','apk','win'].map((key,i)=>`<div class="release-row"><h3>${['macOS','Android','Windows'][i]}</h3><p>${esc(x.platforms[i])}</p><a class="btn small" data-umami-event="download" data-umami-event-from="${key}" href="${attr(c.downloads[key])}">${esc(x.download[i===1?4:3])}</a></div>`).join("");
 const tiers=c.sponsor.tiers.map((t,i)=>`<li><button class="tier" type="button"${SITE.sponsor.tiers[i]?` data-sponsor-amount="${SITE.sponsor.tiers[i]}"`:' data-sponsor-custom'}>${esc(t)}</button></li>`).join("");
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
<script defer src="/language.js"></script>
<script defer src="${previewHref}"></script>
</head>
<body><a class="skip" href="#main">${esc(c.ui.skip)}</a>
<header><div class="wrap nav"><a class="brand" href="/${lang}/"><img alt="" src="/brand-r06.svg"><div>Virgo<span>SUMERY</span></div></a><nav aria-label="${attr(c.ui.nav)}"><a href="#inbox">${esc(x.nav[0])}</a><a href="#notes">${esc(x.nav[1])}</a><a href="#price">${esc(x.nav[2])}</a>${switcher}</nav><a class="btn primary small" href="#download">${esc(x.nav[3])}</a></div></header>
<main id="main"><section class="wrap hero"><h1>${esc(x.hero[0])}<br><span>${esc(x.hero[1])}</span></h1><div class="hero-side"><p>${esc(x.lead)}</p><div class="buttons"><a class="btn primary" href="#download">${esc(x.cta[0])}<svg class="arrow" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 4v15m-6-6 6 6 6-6"/></svg></a><a class="btn" href="#inbox">${esc(x.cta[1])}</a></div><p class="note">${esc(x.state)}</p></div></section>
<section class="wrap preview"><div class="stage"><div class="stage-main"><div class="stage-top"><div class="tabs" role="tablist" aria-label="${esc(x.preview[0])} / ${esc(x.preview[1])}"><button role="tab" aria-selected="true" data-view="inbox">${esc(x.preview[0])}</button><button role="tab" aria-selected="false" data-view="handwriting" tabindex="-1">${esc(x.preview[1])}</button></div></div><div class="desktop-img"><img id="desktop" src="/screens/r06-inbox-1440.png" alt="${attr(x.preview[0])} · Desktop"></div></div><div class="phone"><img id="phone" src="/screens/r06-inbox-390.png" alt="${attr(x.preview[0])} · Mobile"></div></div><div class="caption"><span>${esc(x.preview[2])}</span><span>${esc(x.preview[3])}</span></div></section>
${legacy("how")}${legacy("tasks")}${legacy("reading")}${legacy("views")}${legacy("bounds")}${legacy("trust")}<section id="inbox" class="wrap feature"><div><h2>${esc(x.inbox[0])}<br>${esc(x.inbox[1])}</h2><p class="lede">${esc(x.inbox[2])}</p></div><ul class="feature-list">${x.features.map(([title,desc],i)=>`<li>${icons[i]}<div><h3>${esc(title)}</h3><p>${esc(desc)}</p></div></li>`).join("")}</ul></section>
${legacy("intelligence")}<section class="writing" id="notes"><div class="wrap writing-grid"><div><h2>${esc(x.notes[0])}<br>${esc(x.notes[1])}</h2><p>${esc(x.notes[2])}</p><p>${esc(x.notes[3])}</p></div><figure><picture><source media="(max-width:560px)" srcset="/screens/r06-handwriting-390.png"><img src="/screens/r06-handwriting-1440.png" alt="${attr(x.notes[4])}" loading="lazy"></picture><figcaption>${esc(x.notes[4])}</figcaption></figure></div></section>
${legacy("get")}<section id="download" class="wrap download"><div class="section-title"><h2>${esc(x.download[0])}</h2><p>${esc(x.download[1])}</p></div><div class="release"><div class="release-head"><strong>${esc(x.download[2])}</strong><span>v0.1.2-r2 / r3</span></div>${rows}<div class="release-foot">${esc(x.download[5])}：<a href="${attr(c.downloads.cli)}">${esc(x.download[6])}</a> · ${esc(x.download[7])} <a href="${attr(c.downloads.sums)}">r2</a> / <a href="${attr(c.downloads.androidSums)}">r3</a>.</div><details><summary>${esc(x.download[8])}</summary>${c.installation.map(d=>`<p>${esc(d)}</p>`).join("")}</details></div></section>
${legacy("free")}${legacy("pricing")}<section class="wrap pricing" id="price"><div><h2>${esc(x.pricing[0])}</h2><p>${esc(x.pricing[1])}</p><p class="note">${esc(x.pricing[2])} <a href="mailto:${attr(f.email)}?subject=Virgo%20business%20license">${esc(x.pricing[3])}</a></p></div><div class="support"><h3>${esc(x.pricing[4])}</h3><p>${esc(x.pricing[5])}</p><details class="sponsor"><summary>${esc(x.pricing[6])}</summary><ul class="tiers">${tiers}</ul><p>${esc(c.sponsor.channels)}</p><p role="status" class="sponsor-msg" data-sponsor-msg hidden></p></details></div></section></main>
<footer><div class="wrap footer-grid"><div><div class="footer-brand">Sumery · Virgo</div><p>${esc(f.owner)} · ${esc(x.footer[3])}</p></div><div class="footer-links"><a href="https://sumery.apikv.com/">${esc(x.footer[0])}</a><a href="https://github.com/lens077/ToDo">GitHub</a><a href="/privacy/${lang}/">${esc(x.footer[1])}</a><a href="mailto:${attr(f.email)}">${esc(x.footer[2])}</a></div><p>${esc(x.footer[4])}</p></div><p class="footer-legal">${esc(c.legalNote)} · <a href="${attr(f.icp.href)}">${esc(f.icp.text)}</a> · <a href="${attr(f.police.href)}">${esc(f.police.text)}</a></p></footer></body></html>`;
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
<script defer src="/language-router.js"></script>
<link rel="stylesheet" href="/language-router.css">
</head>
<body>
<p>${links}</p>
</body>
</html>
`;
}
