const languages = new Set(
  Array.from(document.querySelectorAll("[data-lang]"), (link) => link.dataset.lang),
);

let savedLanguage;
try {
  savedLanguage = localStorage.getItem("sumery.lang");
} catch {
  // Fall back to the browser preference when storage is unavailable.
}
const browserLanguages = navigator.languages?.length
  ? navigator.languages
  : [navigator.language || ""];
const browserLanguage = browserLanguages
  .map((language) => language.toLowerCase().split("-")[0])
  .find((language) => languages.has(language));
const language = languages.has(savedLanguage) ? savedLanguage : (browserLanguage || "en");
location.replace(`/${language}/${location.search}${location.hash}`);
