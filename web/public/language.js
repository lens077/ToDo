document.addEventListener("click", (event) => {
  const link = event.target.closest?.("[data-lang]");
  if (!link) return;
  try {
    localStorage.setItem("sumery.lang", link.dataset.lang);
  } catch {
    // Language links still work when storage is unavailable.
  }
});
