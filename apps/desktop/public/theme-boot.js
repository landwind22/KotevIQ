// A classic script in <head>: a module would run after the paint. The language rule is startLanguage's.
{
  const root = document.documentElement;
  let language = null;
  try {
    const theme = localStorage.getItem("kotev.theme");
    if (theme === "dark" || theme === "light") root.dataset.theme = theme;
    language = localStorage.getItem("kotev.language");
  } catch {}
  if (language !== "en" && language !== "fr") language = navigator.language.startsWith("fr") ? "fr" : "en";
  root.lang = language;
}
