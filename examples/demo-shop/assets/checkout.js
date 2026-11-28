/* Checkout flow: identification → shipping → payment → confirmation (hash routed).
 * PLANTED ISSUES (see README.md) are marked with "Planted issue #N". */
(function () {
  "use strict";
  var STEPS = ["identification", "shipping", "payment", "confirmation"];
  var STATE_KEY = "fernhill.checkout";
  var SHIPPING = { standard: 9.9, express: 24.9, pickup: 0 };
  var HIGH_TICKET = 1500;

  function state() { try { return JSON.parse(sessionStorage.getItem(STATE_KEY) || "{}"); } catch (e) { return {}; } }
  function save(patch) { var s = Object.assign(state(), patch); sessionStorage.setItem(STATE_KEY, JSON.stringify(s)); return s; }
  function $(id) { return document.getElementById(id); }
  function go(step) { location.hash = step; }

  function discount() { var s = state(); return s.coupon === "WELCOME10" ? Math.round(Shop.subtotal() * 10) / 100 : 0; }
  function shippingCost() { var s = state(); return s.delivery ? SHIPPING[s.delivery] : null; }
  function total() { return Shop.subtotal() - discount() + (shippingCost() || 0); }

  function renderSummary() {
    var lines = Shop.cartLines();
    var html = '<h2>Order summary</h2>';
    if (!lines.length) html += '<p class="muted">Your cart is empty. <a href="products.html">Shop products</a></p>';
    html += lines.map(function (l) {
      return '<div class="summary-line"><span>' + l.qty + ' × ' + l.product.name + '</span><span>' + Shop.money(l.product.price * l.qty) + '</span></div>';
    }).join("");
    var ship = shippingCost();
    html += '<div class="totals"><div><span>Subtotal</span><span>' + Shop.money(Shop.subtotal()) + '</span></div>' +
      (discount() ? '<div><span>Coupon WELCOME10</span><span>−' + Shop.money(discount()) + '</span></div>' : '') +
      '<div><span>Shipping</span><span>' + (ship === null ? "—" : ship === 0 ? "Free" : Shop.money(ship)) + '</span></div>' +
      '<div class="grand"><span>Total</span><span>' + Shop.money(total()) + '</span></div></div>';
    $("order-summary").innerHTML = html;
  }

  function show(step) {
    if (STEPS.indexOf(step) < 0) step = "identification";
    STEPS.forEach(function (s, i) {
      $("step-" + s).hidden = s !== step;
      var li = document.querySelector('.steps li[data-step="' + s + '"]');
      li.className = s === step ? "current" : i < STEPS.indexOf(step) ? "done" : "";
    });
    // Planted issue #1: returning visitors get a login prompt over the identification step.
    $("login-modal").hidden = !(step === "identification" && Shop.isReturning() && !state().guest);
    if (step === "payment") renderPayment();
    renderSummary();
    window.scrollTo(0, 0);
  }

  // ---- identification
  $("identification-form").addEventListener("submit", function (e) {
    e.preventDefault();
    var email = $("email").value.trim();
    var ok = /^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(email);
    $("email-error").hidden = ok;
    if (!ok) return;
    save({ email: email });
    go("shipping");
  });
  $("login-submit").addEventListener("click", function () { $("login-error").hidden = false; });
  $("continue-as-guest").addEventListener("click", function () { save({ guest: true }); $("login-modal").hidden = true; });

  // ---- shipping
  $("other-options").addEventListener("click", function () {
    var box = $("more-delivery");
    box.hidden = !box.hidden;
    this.setAttribute("aria-expanded", String(!box.hidden));
    this.textContent = box.hidden ? "Other options" : "Fewer options";
  });

  function isSafariUA() {
    var ua = navigator.userAgent;
    return /Safari/.test(ua) && !/Chrome/.test(ua);
  }
  // Delivery ETA formatter. An old workaround skipped creating it on Safari...
  var etaFormatter = isSafariUA() ? null : new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric" });
  function eta(delivery) {
    var days = { standard: 8, express: 2, pickup: 0 }[delivery];
    var d = new Date(); d.setDate(d.getDate() + days);
    return etaFormatter.format(d); // Planted issue #4: TypeError on Safari (etaFormatter is null).
  }

  $("continue-to-payment").addEventListener("click", function () {
    var zip = $("zip").value.trim(), street = $("street").value.trim();
    var delivery = (document.querySelector('input[name="delivery"]:checked') || {}).value || "standard";
    var label = eta(delivery); // throws on Safari before anything visible happens
    var ok = zip.length >= 3 && street.length >= 3;
    $("shipping-error").hidden = ok;
    if (!ok) return;
    save({ zip: zip, city: $("city").value.trim(), street: street, delivery: delivery, eta: label });
    go("payment");
  });

  // ---- payment
  function fillInstallments() {
    var t = total(), sel = $("installments");
    sel.innerHTML = [1, 2, 3, 4, 5, 6, 10].map(function (n) {
      return '<option value="' + n + '">' + n + '× ' + Shop.money(t / n) + (n === 1 ? " (full amount)" : " interest-free") + '</option>';
    }).join("");
  }
  function renderPayment() {
    // Planted issue #5: high-ticket carts see a confusing antifraud banner.
    $("risk-banner").hidden = !(Shop.subtotal() > HIGH_TICKET);
    fillInstallments();
  }
  document.querySelectorAll('input[name="method"]').forEach(function (r) {
    r.addEventListener("change", function () { $("card-fields").hidden = r.value !== "card" || !r.checked; });
  });
  $("coupon-toggle").addEventListener("click", function () {
    var box = $("coupon-box");
    box.hidden = !box.hidden;
    this.setAttribute("aria-expanded", String(!box.hidden));
  });
  $("apply-coupon").addEventListener("click", function () {
    var code = $("coupon").value.trim().toUpperCase();
    if (code === "WELCOME10") {
      save({ coupon: code });
      $("coupon-error").hidden = true;
      $("coupon-ok").hidden = false;
      $("coupon-ok").textContent = "WELCOME10 applied: 10% off.";
      fillInstallments();
      renderSummary();
      return;
    }
    // Planted issue #3: an invalid coupon shows an error AND wipes the payment form.
    $("payment-form").reset();
    $("card-fields").hidden = false;
    fillInstallments();
    $("coupon-ok").hidden = true;
    $("coupon-error").hidden = false;
    $("coupon-error").textContent = "This coupon is not valid.";
  });
  $("place-order").addEventListener("click", function () {
    // Demo only: no network, no validation of payment data.
    var n = "FH-" + String(Math.floor(100000 + Math.random() * 900000));
    $("order-number").textContent = n;
    Shop.writeCart([]);
    sessionStorage.removeItem(STATE_KEY);
    go("confirmation");
  });

  window.addEventListener("hashchange", function () { show(location.hash.slice(1)); });
  if (!Shop.cartLines().length && location.hash.slice(1) !== "confirmation") {
    $("step-identification").insertAdjacentHTML("afterbegin", '<p class="notice">Your cart is empty — add a product first.</p>');
  }
  var s = state();
  if (s.email) $("email").value = s.email;
  show(location.hash.slice(1) || "identification");
})();
