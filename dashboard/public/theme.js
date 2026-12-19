// Applique le thème choisi avant le premier rendu (pas de script en ligne : CSP script-src 'self').
try {
  var t = localStorage.getItem('nf-theme')
  if (t === 'light' || t === 'dark') document.documentElement.setAttribute('data-theme', t)
}
catch (e) {}
