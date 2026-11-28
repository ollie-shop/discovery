/* Fernhill Supply — a fictional demo store for exercising discovery's experience taster.
 * Plain JS, no network calls. Cart lives in localStorage, checkout state in sessionStorage.
 * Planted issues are documented in README.md (test oracle). */
(function () {
  "use strict";

  var CATALOG = [
    { id: "aurora-runner", name: "Aurora Trail Runner", price: 129, category: "Shoes", hue: 18, glyph: "AR",
      blurb: "Grippy, light trail shoe with a rock plate and a roomy toe box." },
    { id: "nimbus-headphones", name: "Nimbus ANC Headphones", price: 349, category: "Audio", hue: 220, glyph: "NH",
      blurb: "Over-ear noise cancelling headphones with 40h battery." },
    { id: "linen-shirt", name: "Linen Camp Shirt", price: 59, category: "Apparel", hue: 95, glyph: "LS",
      blurb: "Breathable washed linen, relaxed fit, coconut buttons." },
    { id: "orbit-watch", name: "Orbit Smartwatch", price: 899, category: "Wearables", hue: 265, glyph: "OW",
      blurb: "Titanium smartwatch with ECG, GPS and a two-day battery." },
    { id: "barista-pro", name: "Barista Pro Espresso Machine", price: 1690, category: "Kitchen", hue: 32, glyph: "BP",
      blurb: "Dual-boiler espresso machine with PID control and a steam wand." },
    { id: "ridge-daypack", name: "Ridge Daypack 22L", price: 89, category: "Bags", hue: 160, glyph: "RD",
      blurb: "Weatherproof 22-litre daypack with a padded laptop sleeve." }
  ];

  var CART_KEY = "fernhill.cart";

  function money(n) {
    return "$" + Number(n).toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  }
  function product(id) {
    return CATALOG.find(function (p) { return p.id === id; }) || null;
  }
  function readCart() {
    try { return JSON.parse(localStorage.getItem(CART_KEY) || "[]"); } catch (e) { return []; }
  }
  function writeCart(lines) {
    localStorage.setItem(CART_KEY, JSON.stringify(lines));
    renderCartCount();
  }
  function addToCart(id, qty) {
    var lines = readCart();
    var line = lines.find(function (l) { return l.id === id; });
    if (line) line.qty += qty; else lines.push({ id: id, qty: qty });
    writeCart(lines);
  }
  function setQty(id, qty) {
    var lines = readCart().map(function (l) { return l.id === id ? { id: id, qty: qty } : l; })
      .filter(function (l) { return l.qty > 0; });
    writeCart(lines);
  }
  function cartLines() {
    return readCart().map(function (l) { return { product: product(l.id), qty: l.qty }; })
      .filter(function (l) { return l.product; });
  }
  function subtotal() {
    return cartLines().reduce(function (sum, l) { return sum + l.product.price * l.qty; }, 0);
  }
  function renderCartCount() {
    var n = readCart().reduce(function (s, l) { return s + l.qty; }, 0);
    document.querySelectorAll("[data-cart-count]").forEach(function (el) { el.textContent = String(n); });
  }
  function art(p, size) {
    return '<div class="art art-' + (size || "md") + '" style="--hue:' + p.hue + '" aria-hidden="true"><span>' +
      p.glyph + "</span></div>";
  }
  function card(p) {
    return '<article class="card">' + art(p) +
      '<div class="card-body"><p class="eyebrow">' + p.category + "</p>" +
      '<h3><a href="product.html?id=' + p.id + '">' + p.name + "</a></h3>" +
      '<p class="price">' + money(p.price) + "</p></div></article>";
  }

  // Returning visitors: `?returning=1` sets a cookie (planted issue #1 reads it).
  (function trackReturning() {
    var params = new URLSearchParams(location.search);
    if (params.get("returning") === "1") document.cookie = "returning=1; path=/; max-age=2592000; SameSite=Lax";
    if (params.get("returning") === "0") document.cookie = "returning=; path=/; max-age=0";
  })();
  function isReturning() {
    return /(?:^|;\s*)returning=1(?:;|$)/.test(document.cookie) || new URLSearchParams(location.search).get("returning") === "1";
  }

  window.Shop = {
    CATALOG: CATALOG, money: money, product: product, addToCart: addToCart, setQty: setQty,
    cartLines: cartLines, subtotal: subtotal, readCart: readCart, writeCart: writeCart,
    art: art, card: card, isReturning: isReturning, renderCartCount: renderCartCount
  };
  document.addEventListener("DOMContentLoaded", renderCartCount);
})();
