// A classic script in <head>: a module would run after the paint.
try {
  const saved = localStorage.getItem("kotev.theme");
  if (saved === "dark" || saved === "light") document.documentElement.dataset.theme = saved;
} catch {}
