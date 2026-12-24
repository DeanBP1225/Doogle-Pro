// Clear Feed — Marketplace local-only helpers (shared by the extension and tests).
// deliveryMethod=local_pick_up is the Facebook Marketplace URL parameter for Local
// pickup. Verified from: (1) Web Applications Stack Exchange answer on hiding
// "Ships to you" listings (facebook.com/marketplace?deliveryMethod=local_pick_up);
// (2) widely cited Marketplace URL filter examples using the same name and value
// (e.g. category URLs with &deliveryMethod=local_pick_up); (3) SerpApi's 2026
// Facebook Marketplace API docs, which list delivery_method=local_pick_up as the
// local-pickup option (API snake_case; the site itself uses camelCase).
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  root.ClearFeedMarketplace = api;
})(typeof globalThis !== 'undefined' ? globalThis : this, function () {
  'use strict';

  const DELIVERY_PARAM = 'deliveryMethod';
  const DELIVERY_VALUE = 'local_pick_up';
  const DELIVERY_KEY = /^delivery[_-]?method$/i;
  const MARKETPLACE_EXCLUDE = /^\/marketplace\/(item|create|you|inbox|notifications?|selling|checkout|profile|shops|orders|cart|payment|transfers?|composer)\b/i;
  const ITEM_HREF = /\/marketplace\/item\//i;
  const ZW = /[\u00ad\u034f\u061c\u115f\u1160\u17b4\u17b5\u180e\u200b-\u200f\u202a-\u202e\u2060-\u206f\ufeff]/g;

  function norm(s) {
    return (s || '').replace(ZW, '').replace(/\s+/g, ' ').trim().toLowerCase();
  }

  // Location-line / badge phrases meaning "shipping only", including common
  // localisations and extra trailing words ("ships to you · 2 days").
  const SHIPS_LINE = new RegExp(
    '^(?:' +
      'ships?\\s*to\\s*you\\b.*' +
      '|shipped\\s+to\\s+you\\b.*' +
      '|shipping\\s+only\\b.*' +
      '|available\\s+for\\s+shipping\\b.*' +
      '|se env[ií]a\\s+(?:a\\s+ti|a\\s+usted|a\\s+tu\\s+domicilio|hasta\\s+ti|a\\s+tu\\s+casa)\\b.*' +
      '|env[ií]os?\\s+a\\s+(?:ti|tu\\s+domicilio|tu\\s+casa)\\b.*' +
      '|(?:livraison|livr[eé]|exp[eé]di[eé])e?s?\\s+chez\\s+vous\\b.*' +
      '|(?:wird\\s+zu\\s+dir\\s+geliefert|versand\\s+an\\s+dich|lieferung\\s+zu\\s+dir)\\b.*' +
      '|envia(?:do)?\\s+(?:para\\s+voc[eê]|at[eé]\\s+voc[eê])\\b.*' +
      '|spedizione\\s+a\\s+domicilio\\b.*' +
    ')$',
    'i'
  );
  const SHIPS_PHRASE = /ships?\s*to\s*you|shipped\s+to\s+you|shipping\s+only|se env[ií]a\s+a\s+(?:ti|tu domicilio)|livraison chez vous|wird zu dir geliefert|envia(?:do)? para voc[eê]|spedizione a domicilio/i;
  const COUNTRY_OR_NONLOCAL = /^(united states|usa|u\.s\.a?\.?|nationwide|online)\b/;

  function isShipsToYouLine(t) {
    t = norm(t);
    if (!t || t.length > 80) return false;
    return SHIPS_LINE.test(t);
  }

  function isShippingOnlyBadge(t) {
    t = norm(t);
    if (!t || t.length > 80) return false;
    if (isShipsToYouLine(t)) return true;
    if (/^(?:shipping|shipped|free shipping|ships free|delivery truck|shipped item)$/.test(t)) return true;
    return SHIPS_PHRASE.test(t) && t.length <= 48;
  }

  function isLocalPlaceLine(t) {
    t = norm(t);
    if (!t || isShipsToYouLine(t) || isMarketplaceAdLine(t)) return false;
    if (COUNTRY_OR_NONLOCAL.test(t)) return false;
    if (/ships|shipping|delivery|nationwide/.test(t)) return false;
    // "Appleton, WI" / "Green Bay, Wisconsin"
    return /^[a-z0-9][a-z0-9 .''’-]{0,40},\s*(?:[a-z]{2}|[a-z]{3,20})$/i.test(t);
  }

  // US states and DC, keyed by lowercase full name and two-letter abbreviation.
  const US_STATE_NAMES = {
    alabama: 'AL', alaska: 'AK', arizona: 'AZ', arkansas: 'AR', california: 'CA',
    colorado: 'CO', connecticut: 'CT', delaware: 'DE', florida: 'FL', georgia: 'GA',
    hawaii: 'HI', idaho: 'ID', illinois: 'IL', indiana: 'IN', iowa: 'IA',
    kansas: 'KS', kentucky: 'KY', louisiana: 'LA', maine: 'ME', maryland: 'MD',
    massachusetts: 'MA', michigan: 'MI', minnesota: 'MN', mississippi: 'MS',
    missouri: 'MO', montana: 'MT', nebraska: 'NE', nevada: 'NV',
    'new hampshire': 'NH', 'new jersey': 'NJ', 'new mexico': 'NM', 'new york': 'NY',
    'north carolina': 'NC', 'north dakota': 'ND', ohio: 'OH', oklahoma: 'OK',
    oregon: 'OR', pennsylvania: 'PA', 'rhode island': 'RI', 'south carolina': 'SC',
    'south dakota': 'SD', tennessee: 'TN', texas: 'TX', utah: 'UT', vermont: 'VT',
    virginia: 'VA', washington: 'WA', 'west virginia': 'WV', wisconsin: 'WI',
    wyoming: 'WY', 'district of columbia': 'DC'
  };
  const US_STATES = {};
  Object.keys(US_STATE_NAMES).forEach((name) => {
    const ab = US_STATE_NAMES[name];
    US_STATES[name] = ab;
    US_STATES[ab.toLowerCase()] = ab;
  });

  // Sponsored Marketplace tiles use the location line "Ad from seller" (or "Sponsored").
  function isMarketplaceAdLine(t) {
    t = norm(t);
    if (!t || t.length > 80) return false;
    if (/^ad\s*(?:from\s+seller|·\s*from\s+seller|•\s*from\s+seller)\b/.test(t)) return true;
    if (/^sponsored(?:\s+(?:by|for)\b.*|\s+listing|\s+ad)?$/.test(t)) return true;
    if (/^sponsored\b/.test(t) && t.length <= 40) return true;
    return false;
  }

  // "Appleton, WI" / "Zephyrhills, FL" / "Freedom, Wisconsin" / "Within 40 mi of Freedom, WI"
  function parsePlaceState(t) {
    t = norm(t);
    if (!t || isShipsToYouLine(t) || isMarketplaceAdLine(t)) return null;
    const re = /([a-z0-9][a-z0-9 .''’-]{0,40}),\s*([a-z]{2}|[a-z]{3,}(?:\s+[a-z]+){0,2})\b/g;
    let m, last = null;
    while ((m = re.exec(t))) last = m;
    if (!last) return null;
    return US_STATES[last[2].trim()] || null;
  }

  function parseAllowedStates(input) {
    if (input == null || input === '') return [];
    const parts = Array.isArray(input) ? input : String(input).split(/[\s,;+/]+/);
    const out = [];
    const seen = {};
    for (let i = 0; i < parts.length; i++) {
      const key = norm(String(parts[i] || ''));
      if (!key) continue;
      const ab = US_STATES[key];
      if (ab && !seen[ab]) { seen[ab] = true; out.push(ab); }
    }
    return out;
  }

  // Read the buyer's Marketplace location from page chrome (not listing tiles).
  // Returns a state abbreviation, or null if it cannot be determined.
  function detectMarketplaceLocationState(root) {
    if (!root) return null;
    const tryText = (t) => parsePlaceState(t);
    const consider = (el) => {
      if (!el || (el.closest && el.closest('a[href*="/marketplace/item/"]'))) return null;
      if (el.getAttribute) {
        const a = tryText(el.getAttribute('aria-label')) || tryText(el.getAttribute('title'));
        if (a) return a;
      }
      if (!el.childNodes) return null;
      let raw = '';
      for (let i = 0; i < el.childNodes.length; i++) {
        const n = el.childNodes[i];
        if (n.nodeType === 3) raw += n.nodeValue || '';
      }
      if (raw && raw.replace(ZW, '').trim()) return tryText(raw);
      const t = (el.textContent || '');
      if (t && t.length <= 80) return tryText(t);
      return null;
    };
    const sel = 'button, [role="button"], a, [aria-label], [role="navigation"] span, header span, [role="main"] span';
    const nodes = root.querySelectorAll ? root.querySelectorAll(sel) : [];
    for (let i = 0; i < nodes.length; i++) {
      const st = consider(nodes[i]);
      if (st) return st;
    }
    return null;
  }

  // Manual comma-separated list wins; otherwise the state from the Marketplace location chip.
  function resolveAllowedStates(manual, root) {
    const listed = parseAllowedStates(manual);
    if (listed.length) return listed;
    const detected = detectMarketplaceLocationState(root);
    return detected ? [detected] : [];
  }

  function isMarketplaceBrowsePath(pathname) {
    pathname = pathname || '';
    if (!/^\/marketplace(\/|$)/i.test(pathname)) return false;
    if (MARKETPLACE_EXCLUDE.test(pathname)) return false;
    return true;
  }

  function paramsOf(searchOrUrl) {
    let search = searchOrUrl || '';
    if (/^[a-z]+:/i.test(search) || search.startsWith('//')) {
      try { search = new URL(search).search; } catch (e) { /* keep */ }
    }
    if (search[0] === '?') search = search.slice(1);
    return new URLSearchParams(search);
  }

  function hasDeliveryMethodParam(searchOrUrl) {
    const params = paramsOf(searchOrUrl);
    for (const k of params.keys()) if (DELIVERY_KEY.test(k)) return true;
    return false;
  }

  function withLocalPickupParam(href, base) {
    const url = new URL(href, base || 'https://www.facebook.com');
    if (hasDeliveryMethodParam(url.search)) return url.href;
    url.searchParams.set(DELIVERY_PARAM, DELIVERY_VALUE);
    return url.href;
  }

  function isItemLink(el) {
    if (!el || !el.getAttribute) return false;
    return el.tagName === 'A' && ITEM_HREF.test(el.getAttribute('href') || '');
  }

  function itemLinkOf(el) {
    if (!el) return null;
    if (el.closest) {
      const a = el.closest('a[href*="/marketplace/item/"]');
      if (a) return a;
    }
    return (el.querySelector && el.querySelector('a[href*="/marketplace/item/"]')) || null;
  }

  // Climb to the grid/flex cell that owns this listing, so display:none leaves no hole.
  function marketplaceCellOf(el) {
    const link = isItemLink(el) ? el : itemLinkOf(el);
    if (!link) return null;
    const doc = link.ownerDocument || (typeof document !== 'undefined' ? document : null);
    let cell = link;
    for (let i = 0; i < 14 && cell.parentElement; i++) {
      const p = cell.parentElement;
      if (!p || (doc && (p === doc.body || p === doc.documentElement))) break;
      const role = (p.getAttribute && p.getAttribute('role')) || '';
      if (role === 'main' || role === 'feed') return cell;
      let itemKids = 0;
      for (const c of p.children) {
        if (c && (isItemLink(c) || (c.querySelector && c.querySelector('a[href*="/marketplace/item/"]')))) {
          itemKids++;
          if (itemKids >= 2) return cell;
        }
      }
      try {
        const win = (doc && doc.defaultView) || (typeof window !== 'undefined' ? window : null);
        const cs = win && win.getComputedStyle ? win.getComputedStyle(p) : null;
        if (cs && /grid|flex/.test(cs.display) && p.children.length >= 2) return cell;
      } catch (e) { /* ignore */ }
      cell = p;
    }
    return link.parentElement || link;
  }

  function collectSignals(el) {
    const lines = [];
    const badges = [];
    const add = (t, into) => {
      t = norm(t);
      if (t && t.length <= 80) into.push(t);
    };
    if (!el) return { lines, badges };
    if (el.querySelectorAll) {
      for (const n of el.querySelectorAll('[aria-label], [title], [alt], img, svg, [role="img"]')) {
        if (n.getAttribute) {
          add(n.getAttribute('aria-label'), badges);
          add(n.getAttribute('title'), badges);
          add(n.getAttribute('alt'), badges);
        }
      }
    }
    const doc = el.ownerDocument || (typeof document !== 'undefined' ? document : null);
    if (doc && doc.createTreeWalker && el.nodeType === 1) {
      const walker = doc.createTreeWalker(el, 4 /* SHOW_TEXT */);
      let node;
      while ((node = walker.nextNode())) {
        const raw = node.nodeValue;
        if (!raw || !raw.replace(ZW, '').trim()) continue;
        add(raw, lines);
      }
    }
    return { lines, badges };
  }

  function signalsRoot(cell, link) {
    if (!cell) return link;
    const items = cell.querySelectorAll ? cell.querySelectorAll('a[href*="/marketplace/item/"]') : [];
    if (items.length <= 1) return cell;
    return link || items[0];
  }

  function shippedOnlyReason(cell, link) {
    const hit = tileHideReason(cell, link, { hideShipped: true, hideOutOfState: false, hideAds: false });
    return hit && hit.why === 'marketplace-shipped' ? hit.via : '';
  }

  function isShippedOnlyTile(cell, link) {
    return !!shippedOnlyReason(cell, link);
  }

  function tileHideReason(cell, link, options) {
    options = options || {};
    const hideAds = !!options.hideAds;
    const hideShipped = options.hideShipped !== false;
    const hideOutOfState = !!options.hideOutOfState;
    const allowed = parseAllowedStates(options.allowedStates || []);
    const scope = signalsRoot(cell, link);
    const { lines, badges } = collectSignals(scope);
    const all = lines.concat(badges);
    if (hideAds) {
      const ad = all.find(isMarketplaceAdLine);
      if (ad) return { why: 'marketplace-ad', via: 'location "' + ad + '"' };
    }
    if (hideShipped) {
      const hasLocal = lines.some(isLocalPlaceLine) || badges.some(isLocalPlaceLine);
      if (!hasLocal) {
        const shipLine = lines.find(isShipsToYouLine);
        if (shipLine) return { why: 'marketplace-shipped', via: 'location "' + shipLine + '"' };
        const badge = badges.find(isShippingOnlyBadge) || lines.find(isShippingOnlyBadge);
        if (badge) return { why: 'marketplace-shipped', via: 'shipping badge "' + badge + '"' };
      }
    }
    // Out-of-state: only when we have an allowed-state list. No parseable state = keep.
    if (hideOutOfState && allowed.length) {
      const places = all.filter(isLocalPlaceLine);
      for (let i = 0; i < places.length; i++) {
        const st = parsePlaceState(places[i]);
        if (st && allowed.indexOf(st) === -1) {
          return { why: 'marketplace-shipped', via: 'out of state "' + places[i] + '"' };
        }
      }
    }
    return null;
  }

  function scanMarketplaceTiles(root, hideFn, options) {
    if (!root) return 0;
    options = options || {};
    const opts = {
      hideShipped: options.hideShipped !== false,
      hideOutOfState: !!options.hideOutOfState,
      hideAds: !!options.hideAds,
      allowedStates: options.allowedStates || []
    };
    if (opts.hideOutOfState && !parseAllowedStates(opts.allowedStates).length && options.autoDetect !== false) {
      opts.allowedStates = resolveAllowedStates('', root);
    }
    const links = [];
    if (root.nodeType === 1) {
      if (isItemLink(root)) links.push(root);
      if (root.querySelectorAll) {
        for (const a of root.querySelectorAll('a[href*="/marketplace/item/"]')) links.push(a);
      }
    } else if (root.querySelectorAll) {
      for (const a of root.querySelectorAll('a[href*="/marketplace/item/"]')) links.push(a);
    }
    const seen = typeof Set === 'function' ? new Set() : null;
    const done = seen || [];
    let n = 0;
    for (const a of links) {
      const cell = marketplaceCellOf(a);
      if (!cell) continue;
      if (seen) { if (seen.has(cell)) continue; seen.add(cell); }
      else { if (done.indexOf(cell) !== -1) continue; done.push(cell); }
      const hit = tileHideReason(cell, a, opts);
      if (hit) { hideFn(cell, hit.why, hit.via); n++; }
    }
    return n;
  }

  return {
    DELIVERY_PARAM, DELIVERY_VALUE, US_STATES,
    norm, isShipsToYouLine, isShippingOnlyBadge, isLocalPlaceLine, isMarketplaceAdLine,
    parsePlaceState, parseAllowedStates, detectMarketplaceLocationState, resolveAllowedStates,
    isMarketplaceBrowsePath, hasDeliveryMethodParam, withLocalPickupParam,
    marketplaceCellOf, shippedOnlyReason, isShippedOnlyTile, tileHideReason, scanMarketplaceTiles
  };
});
