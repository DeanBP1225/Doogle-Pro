// Clear Feed — content script (v1.6.2). Runs only on facebook.com pages listed in manifest.json.
// Everything happens locally in this tab: no network requests, no data collection.
(function () {
  'use strict';
  // document-start: <html> may not exist yet; start as soon as it does.
  function main() {

  // ---- Settings (chrome.storage.local; defaults until loaded) ----
  const opts = { enabled: true, hideSuggested: true, hideRail: true, hideMarketplaceShipped: true, marketplaceAllowedStates: '', debug: false };
  const dbg = (...a) => { if (opts.debug) console.log(...a); };

  // Pre-hide (experimental in the userscript) is not used by the extension.
  const PRE_SEL = '[role="main"] [aria-posinset], [role="main"] [data-pagelet^="FeedUnit"]';
  const MAX_WAIT_MS = 1500;
  const NOHEADER_MS = 300;
  const FAILSAFE_MS = 5000;
  const PREHIDE = false;

  const AD_LABELS = new Set(['ad', 'sponsored']);
  const SUGGESTED_LABELS = new Set(['suggested for you']);
  const ZW = /[\u00ad\u034f\u061c\u115f\u1160\u17b4\u17b5\u180e\u200b-\u200f\u202a-\u202e\u2060-\u206f\ufeff]/g;
  const HEADER_PX = 220;      // label must sit within this many px of the post's top edge
  const MAX_LABEL_LEN = 40;   // ignore candidate labels with more text than this
  const stats = { ads: 0, suggested: 0, rail: 0, marketplace: 0, scans: 0, okLabel: 0, okNoHeader: 0, okTimeout: 0, adMsAvg: 0, adMsMax: 0, adsTimed: 0, adsShownFirst: 0, styleGen: 0, prehide: false, adsHitScreen: 0, screenMsAvg: 0, screenMsMax: 0 };
  let screenMsSum = 0;
  let adMsSum = 0;
  let cache = new WeakMap();
  let structCache = new WeakMap(); // element -> signature when the structural check last ran

  const norm = (s) => (s || '').replace(ZW, '').replace(/\s+/g, ' ').trim().toLowerCase();
  const core = (t) => t.replace(/^[\s·•|]+|[\s·•|]+$/g, '').trim();

  function isHiddenEl(el) {
    const cs = getComputedStyle(el);
    if (cs.display === 'none' || cs.visibility === 'hidden' || cs.visibility === 'collapse') return true;
    if (parseFloat(cs.opacity) === 0) return true;
    if (parseFloat(cs.fontSize) === 0) return true;
    if (cs.position === 'absolute' || cs.position === 'fixed') {
      const r = el.getBoundingClientRect();
      if (r.width <= 1 || r.height <= 1) return true;
    }
    return false;
  }

  // Text of an SVG <text>/<symbol>; tspans with x positions are re-ordered left to right.
  function svgText(el) {
    const spans = el.querySelectorAll('tspan[x]');
    if (spans.length > 1) {
      return Array.from(spans)
        .map(s => ({ x: parseFloat(s.getAttribute('x')) || 0, t: s.textContent }))
        .sort((a, b) => a.x - b.x).map(o => o.t).join('');
    }
    return el.textContent || '';
  }

  // Extract the local fragment ID from an SVG <use> element's href / xlink:href.
  function svgRefId(el) {
    const raw = el.getAttribute('href') || el.getAttribute('xlink:href') ||
      el.getAttributeNS('http://www.w3.org/1999/xlink', 'href') ||
      (el.href && (el.href.baseVal || el.href.animVal)) || '';
    const ref = raw.trim();
    if (!ref) return '';
    if (ref[0] === '#') return ref.slice(1);
    const hash = ref.indexOf('#');
    if (hash < 0) return '';
    try {
      const u = new URL(ref, location.href);
      if (u.origin === location.origin && u.pathname === location.pathname && u.search === location.search) {
        return u.hash.slice(1);
      }
    } catch (e) { /* ignore */ }
    return '';
  }

  // Remember short label text for elements by ID so that if Facebook discards an SVG <text> or
  // aria-labelledby target right after painting/a11y computation, we still know what it said.
  const idTextCache = new Map();
  const MAX_ID_CACHE = 800;
  function rememberIdText(id, text) {
    if (!id) return;
    const t = core(norm(text));
    if (!t || t.length > MAX_LABEL_LEN) return;
    if (idTextCache.size >= MAX_ID_CACHE && !idTextCache.has(id)) {
      idTextCache.delete(idTextCache.keys().next().value);
    }
    idTextCache.set(id, t);
  }
  function snapshotIds(node) {
    if (!node || node.nodeType !== 1) return;
    const visit = (el) => {
      if (!el.id) return;
      const tag = el.tagName.toLowerCase();
      if (tag === 'text' || tag === 'tspan') {
        rememberIdText(el.id, svgText(el));
      } else if (tag === 'svg' || tag === 'g' || tag === 'symbol' || tag === 'defs') {
        const directText = el.querySelector('text');
        if (directText) { rememberIdText(el.id, svgText(directText)); return; }
        const innerUse = el.querySelector('use');
        if (innerUse) {
          const info = resolveUseInfo(innerUse);
          if (info.text) rememberIdText(el.id, info.text);
        } else {
          const t = el.textContent || '';
          if (t.trim() && t.length <= 120) rememberIdText(el.id, t);
        }
      } else {
        const t = el.textContent || '';
        if (t.trim() && t.length <= 120) rememberIdText(el.id, t);
      }
    };
    visit(node);
    if (node.childElementCount) {
      for (const c of node.querySelectorAll('[id]')) visit(c);
    }
  }

  // Facebook chains SVG references: <use href="#A"> -> <svg id="A"><use href="#B"> -> ... ->
  // <text id="Z">Sponsored</text>. Follow up to 64 hops (with cycle guard) to the element that
  // holds the text, falling back to idTextCache if Facebook discarded the target node.
  const MAX_USE_HOPS = 64;
  function resolveUseInfo(use) {
    let cur = use;
    const visited = new Set();
    let lastId = '';
    for (let i = 0; i < MAX_USE_HOPS; i++) {
      const id = svgRefId(cur);
      if (!id) return { target: null, text: '', id: lastId, hops: i, reason: 'no-ref' };
      lastId = id;
      if (visited.has(id)) return { target: null, text: '', id, hops: i, reason: 'cycle' };
      visited.add(id);
      const t = document.getElementById(id);
      if (!t) {
        const cached = idTextCache.get(id);
        if (cached) return { target: null, text: cached, id, hops: i + 1, reason: 'cached' };
        return { target: null, text: '', id, hops: i + 1, reason: 'missing' };
      }
      const tag = t.tagName.toLowerCase();
      if (tag === 'use') { cur = t; continue; }
      if (tag === 'text') {
        const txt = svgText(t);
        if (txt) for (const vid of visited) rememberIdText(vid, txt);
        return { target: t, text: txt, id, hops: i + 1, reason: 'ok' };
      }
      const directText = t.querySelector('text');
      if (directText) {
        const txt = svgText(directText);
        if (txt) for (const vid of visited) rememberIdText(vid, txt);
        return { target: directText, text: txt, id, hops: i + 1, reason: 'ok' };
      }
      const innerUse = t.querySelector('use');
      if (innerUse) { cur = innerUse; continue; }
      const txt = svgText(t);
      if (txt) for (const vid of visited) rememberIdText(vid, txt);
      return { target: t, text: txt, id, hops: i + 1, reason: 'ok' };
    }
    return { target: null, text: '', id: lastId, hops: MAX_USE_HOPS, reason: 'hop-limit' };
  }
  function resolveUse(use) {
    return resolveUseInfo(use).target;
  }

  // Layout-free header test: the label and the post's name block must meet in a container that
  // holds nothing else Facebook tags (message, image, title, description, CTA, buttons...).
  const PN_SEL = '[data-ad-rendering-role="profile_name"]';
  function inHeaderStructurally(el, unit) {
    const pn = unit.querySelector(PN_SEL);
    if (!pn || pn.contains(el)) return false;
    let a = el.parentElement;
    while (a && a !== unit && !a.contains(pn)) a = a.parentElement;
    if (!a || a === unit) return false;
    for (const r of a.querySelectorAll('[data-ad-rendering-role]')) {
      if (r.getAttribute('data-ad-rendering-role') !== 'profile_name' && !pn.contains(r)) return false;
    }
    return !a.querySelector('[data-ad-preview], [role="article"]');
  }

  // Visible text of a small element: skips CSS-hidden decoy spans, resolves SVG <use>.
  function visibleText(el, depth) {
    depth = depth || 0;
    if (depth > 12) return '';
    let out = '';
    for (const n of el.childNodes) {
      if (n.nodeType === 3) { out += n.nodeValue; continue; }
      if (n.nodeType !== 1) continue;
      const tag = n.tagName.toLowerCase();
      if (tag === 'use') { const info = resolveUseInfo(n); if (info.text) out += info.text; continue; }
      if (tag === 'text') { out += svgText(n); continue; }
      if (tag === 'style' || tag === 'script' || tag === 'title') continue;
      if (tag !== 'svg' && tag !== 'g' && isHiddenEl(n)) continue;
      out += visibleText(n, depth + 1);
    }
    return out;
  }

  // Text as actually painted: only text boxes inside the element's clipped area, read in
  // screen order (top-to-bottom, left-to-right). Defeats letter-scramble labels where decoy
  // letters are pushed outside an overflow:hidden box or reordered with CSS.
  function geomText(el) {
    const er = el.getBoundingClientRect();
    if (!er.width || !er.height) return '';
    let clip = { l: er.left, t: er.top, r: er.right, b: er.bottom };
    let useClip = false;
    for (let a = el, i = 0; a && i < 6; a = a.parentElement, i++) {
      const cs = getComputedStyle(a);
      if (cs.overflow !== 'visible' || cs.overflowX !== 'visible' || cs.overflowY !== 'visible' || (cs.clipPath && cs.clipPath !== 'none')) {
        const r = a.getBoundingClientRect();
        clip = { l: Math.max(clip.l, r.left), t: Math.max(clip.t, r.top), r: Math.min(clip.r, r.right), b: Math.min(clip.b, r.bottom) };
        useClip = true;
      }
    }
    if (!useClip) clip = { l: er.left - 2, t: er.top - 2, r: er.right + 2, b: er.bottom + 2 };
    const parts = [];
    const tw = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    const range = document.createRange();
    let n, count = 0;
    while ((n = tw.nextNode()) && count++ < 200) {
      if (!n.nodeValue || !n.nodeValue.replace(ZW, '').trim()) continue;
      const p = n.parentElement;
      if (p && p !== el && isHiddenEl(p)) continue;
      range.selectNodeContents(n);
      for (const r of range.getClientRects()) {
        if (r.width < 0.5 || r.height < 0.5) continue;
        const cx = (r.left + r.right) / 2, cy = (r.top + r.bottom) / 2;
        if (cx < clip.l || cx > clip.r || cy < clip.t || cy > clip.b) continue;
        parts.push({ x: r.left, y: Math.round(cy / 6), t: n.nodeValue });
        break;
      }
    }
    parts.sort((a, b) => a.y - b.y || a.x - b.x);
    return parts.map(o => o.t).join('');
  }

  // All plausible "label texts" for a candidate element. Returns [{text, via}].
  function labelTexts(el) {
    const out = [];
    const add = (t, via) => { t = core(norm(t)); if (t && t.length <= MAX_LABEL_LEN) out.push({ text: t, via }); };
    const tag = el.tagName.toLowerCase();
    if (tag === 'use') {
      const info = resolveUseInfo(el);
      if (info.target) {
        add(info.text, 'svg-use #' + info.target.id);
        add(info.target.textContent, 'svg-use-raw #' + info.target.id);
      } else if (info.text) {
        add(info.text, 'svg-use-cached #' + info.id);
      }
      return out;
    }
    if (tag === 'text') { add(svgText(el), 'svg-text'); return out; }
    const nlen = norm(el.textContent).length;
    if (nlen <= MAX_LABEL_LEN) add(visibleText(el), 'visible-text');
    if (nlen > 0 && nlen <= 80) add(geomText(el), 'painted-text');
    const al = el.getAttribute('aria-label');
    if (al) add(al, 'aria-label');
    const lb = el.getAttribute('aria-labelledby');
    if (lb) {
      let joined = '';
      for (const id of lb.split(/\s+/)) {
        if (!id) continue;
        const t = document.getElementById(id);
        if (t) {
          rememberIdText(id, t.textContent);
          add(t.textContent, 'aria-labelledby #' + id);
          add(visibleText(t), 'aria-labelledby-visible #' + id);
          joined += t.textContent;
        } else {
          const cached = idTextCache.get(id);
          if (cached) {
            add(cached, 'aria-labelledby-cached #' + id);
            joined += cached;
          }
        }
      }
      add(joined, 'aria-labelledby(joined)');
    }
    return out;
  }

  function classifyLabel(el) {
    if (el.tagName === 'A') {
      const href = el.getAttribute('href') || '';
      if (/\/ads\/about|\/ads\/preferences|ads\/activity/.test(href)) return { why: 'ad', via: 'href ' + href.slice(0, 60) };
    }
    for (const { text, via } of labelTexts(el)) {
      if (AD_LABELS.has(text)) return { why: 'ad', via: via + ' = "' + text + '"' };
      if (SUGGESTED_LABELS.has(text)) return { why: 'suggested', via: via + ' = "' + text + '"' };
    }
    return null;
  }

  // Find the whole feed post that contains a label element.
  function feedUnitOf(el) {
    const done = el.closest('[data-fchidden]');
    if (done) return done;
    const pagelet = el.closest('[data-pagelet^="FeedUnit"]');
    if (pagelet) return pagelet;
    const pos = el.closest('[aria-posinset]');
    if (pos) return pos;
    let art = el.closest('[role="article"]');
    while (art && art.parentElement) {
      const outer = art.parentElement.closest('[role="article"]');
      if (!outer) break;
      art = outer;
    }
    const base = art || el;
    const feed = base.closest('[role="feed"]');
    if (feed) {
      let n = base;
      while (n.parentElement && n.parentElement !== feed) n = n.parentElement;
      if (n !== feed) return n;
    }
    if (art) return art;
    // Fallback: the largest ancestor that contains exactly one post header (profile name).
    const PN = '[data-ad-rendering-role="profile_name"]';
    let best = null;
    for (let a = el.parentElement, i = 0; a && a !== document.body && i < 40; a = a.parentElement, i++) {
      if (a.matches('[role="main"]')) break;
      const c = a.querySelectorAll(PN).length;
      if (c > 1) break;
      if (c === 1) best = a;
    }
    if (best && best.offsetHeight >= 150) return best;
    // Fallback: climb to the element whose siblings look like other posts (same width, tall).
    let a = el;
    for (let i = 0; i < 30 && a && a.parentElement; i++) {
      const p = a.parentElement;
      if (p === document.body || p.matches('[role="main"]')) return null;
      if (a.offsetHeight >= 150) {
        const w = a.offsetWidth;
        const similar = Array.from(p.children).filter(c => c !== a && c.offsetHeight >= 100 && Math.abs(c.offsetWidth - w) <= 2).length;
        if (similar >= 2) return a;
      }
      a = p;
    }
    return null;
  }

  function wantHidden(why) {
    return opts.enabled && (why === 'ad' || why === 'marketplace-ad' || (why === 'suggested' && opts.hideSuggested) || (why === 'rail' && opts.hideRail) || (why === 'marketplace-shipped' && opts.hideMarketplaceShipped));
  }
  function applyOne(unit) {
    if (wantHidden(unit.dataset.fchidden)) unit.style.setProperty('display', 'none', 'important');
    else unit.style.removeProperty('display');
  }
  function applyAll() { for (const u of document.querySelectorAll('[data-fchidden]')) applyOne(u); }
  function hide(unit, why, via) {
    if (!opts.enabled || unit.dataset.fchidden) return;
    unit.dataset.fchidden = why;
    applyOne(unit);
    if (why === 'ad' || why === 'marketplace-ad') { stats.ads++; bumpTotal(); } else if (why === 'suggested') stats.suggested++; else if (why === 'rail') stats.rail++; else if (why === 'marketplace-shipped') stats.marketplace++;
    if (why === 'ad') {
      const t0 = firstSeen.get(unit);
      if (t0 !== undefined) {
        const ms = Math.round(performance.now() - t0);
        stats.adsTimed++; adMsSum += ms;
        stats.adMsAvg = Math.round(adMsSum / stats.adsTimed);
        stats.adMsMax = Math.max(stats.adMsMax, ms);
      }
      if (unit.dataset.fcOk) stats.adsShownFirst++;   // was revealed before being caught
      // Time the ad spent inside the viewport before being hidden (what you actually see).
      const ts = onScreen.get(unit);
      if (ts !== undefined) {
        const ms = Math.round(performance.now() - ts);
        stats.adsHitScreen++; screenMsSum += ms;
        stats.screenMsAvg = Math.round(screenMsSum / stats.adsHitScreen);
        stats.screenMsMax = Math.max(stats.screenMsMax, ms);
      }
    }
    const who = (unit.querySelector('h2, h3, h4, strong') || {}).textContent || '';
    dbg('[Clear Feed] hid ' + why + ' "' + who.trim().slice(0, 50) + '" via ' + via, stats);
  }

  const CAND_SEL = [
    'a[href*="/ads/about"]', '[aria-labelledby]', 'svg use', 'svg text',
    'a[role="link"]', 'span[role="link"]', 'a[href="#"]', 'h2 ~ * a', 'h3 ~ * a', 'h4 ~ * a', 'span'
  ].join(',');

  const LINKISH = 'a, [role="link"]';
  const SKIP_SEL = '[data-fchidden], [role="dialog"]';
  // Right column / top bar are skipped, but only when they don't wrap the main feed
  // (in Dean's real page the whole [role=main] sits inside a [role=banner] element).
  function outsideFeedChrome(el) {
    const m = el.closest('[role="main"]');
    for (const sel of ['[role="complementary"]', '[role="banner"]']) {
      const c = el.closest(sel);
      if (c && !(m && c.contains(m))) return true;
    }
    return false;
  }

  // Cheap signature of everything a label's text depends on. If unchanged, skip re-classifying.
  // styleGen changes whenever a stylesheet arrives: at document-start Facebook's CSS is not
  // loaded yet, so sizes/positions (and letter-scramble painting) are wrong until it is.
  function signature(el, r) {
    let sig = 'g' + stats.styleGen + '|' + (r ? Math.round(r.width) + 'x' + Math.round(r.height) : '') + '|' + el.tagName + '|' + (el.getAttribute('aria-label') || '') + '|' + (el.getAttribute('href') || '');
    const lb = el.getAttribute('aria-labelledby');
    if (lb) for (const id of lb.split(/\s+/)) { const t = id && document.getElementById(id); sig += '|L' + (t ? t.textContent : (id && idTextCache.get(id)) || '?'); }
    const uses = el.tagName.toLowerCase() === 'use' ? [el] : el.querySelectorAll('use');
    for (const u of uses) { const info = resolveUseInfo(u); sig += '|U' + (info.text || '?'); }
    return sig + '|' + (el.textContent || '').slice(0, 80);
  }

  // Check one candidate label element; hides its post if it is an ad label in the header.
  function checkEl(el) {
    if (!el.isConnected || el.closest(SKIP_SEL) || outsideFeedChrome(el)) return;
    const tag = el.tagName.toLowerCase();
    if (tag === 'span' && !el.hasAttribute('aria-labelledby') && norm(el.textContent).length > 30) return;
    // 1) Structural path (v1.5): works at insertion time, before layout or visibility.
    if ((tag === 'use' || el.hasAttribute('aria-labelledby')) && structCache.get(el) !== signature(el, null)) {
      structCache.set(el, signature(el, null));
      const hit0 = classifyLabel(el);
      if (hit0 && hit0.why === 'ad') {
        const unit0 = feedUnitOf(el);
        if (unit0 && !unit0.dataset.fchidden && inHeaderStructurally(el, unit0)) { hide(unit0, 'ad', hit0.via + ' [header structure]'); return; }
      }
    }
    // 2) Geometry path (v1.3): needs layout.
    const box = (tag === 'use' || tag === 'text') ? (el.closest('svg') || el) : el;
    const r = box.getBoundingClientRect();
    if (r.height === 0) return;                 // not laid out yet: don't cache, retry later
    const sig = signature(el, r);
    if (cache.get(el) === sig) return;
    if (r.height > 60) { cache.set(el, sig); return; }
    const hit = classifyLabel(el);
    if (!hit) {
      // Only remember "not an ad" when there was real text to judge; empty labels get rechecked.
      if (labelTexts(el).length) cache.set(el, sig);
      return;
    }
    if (hit.why === 'ad' && tag === 'span' && !el.hasAttribute('aria-labelledby') && !el.closest(LINKISH)) { cache.set(el, sig); return; }
    const unit = feedUnitOf(el);
    if (!unit) return;                          // post wrapper not identifiable yet: retry later
    if (unit.dataset.fchidden) return;
    const ur = unit.getBoundingClientRect();
    if (r.top - ur.top > HEADER_PX || r.top < ur.top - 5) {
      dbg('[Clear Feed] label "' + hit.via + '" not in header region, ignored');
      cache.set(el, sig);
      return;
    }
    hide(unit, hit.why, hit.via);
  }

  // Periodic rescans use a lighter selector (plain spans are covered via their parent link,
  // and new spans are always checked by the fast path when they are added).
  const LIGHT_SEL = 'a[href*="/ads/about"], [aria-labelledby], svg use, a[role="link"], span[role="link"], a[href="#"], span[dir="auto"]';
  let firstScan = true;
  function scanFeed() {
    const root = document.querySelector('[role="main"]') || document.body;
    if (!root) return;
    const sel = firstScan ? CAND_SEL : LIGHT_SEL;
    firstScan = false;
    for (const el of root.querySelectorAll(sel)) checkEl(el);
  }

  // Right rail: hide the block whose heading is exactly "Sponsored".
  function scanRail() {
    for (const rail of document.querySelectorAll('[role="complementary"]')) {
      for (const h of rail.querySelectorAll('h2, h3, h4, span[dir="auto"], span')) {
        if ((h.textContent || '').length > 20 || h.closest('[data-fchidden]')) continue;
        if (core(norm(visibleText(h))) !== 'sponsored') continue;
        let box = h;
        while (box.parentElement && box.parentElement !== rail) {
          const p = box.parentElement;
          const otherHead = Array.from(p.querySelectorAll('h2, h3, h4')).some(x => !x.contains(h) && !h.contains(x) && core(norm(x.textContent)) !== 'sponsored');
          if (otherHead) break;
          box = p;
        }
        if (box !== rail) hide(box, 'rail', 'right-rail heading "Sponsored"');
      }
    }
  }

  function scanMarketplace() {
    if (!opts.enabled) return;
    const MP = typeof ClearFeedMarketplace !== 'undefined' ? ClearFeedMarketplace : null;
    if (!MP || !MP.isMarketplaceBrowsePath(location.pathname)) return;
    const local = !!opts.hideMarketplaceShipped;
    const allowed = local ? MP.resolveAllowedStates(opts.marketplaceAllowedStates, document) : [];
    try {
      MP.scanMarketplaceTiles(document, function (cell, why, via) {
        if (cell.dataset.fchidden) return;
        hide(cell, why, via);
      }, {
        hideShipped: local,
        hideOutOfState: local,
        hideAds: true,
        allowedStates: allowed,
        autoDetect: false
      });
    } catch (e) { dbg('[Clear Feed] marketplace scan error', e); }
  }
  let deliveryHooked = false;
  let applyingDelivery = false;
  let lastDeliveryHref = '';
  function applyDeliveryFilter() {
    if (applyingDelivery) return;
    if (!opts.enabled || !opts.hideMarketplaceShipped) return;
    const MP = typeof ClearFeedMarketplace !== 'undefined' ? ClearFeedMarketplace : null;
    if (!MP || !MP.isMarketplaceBrowsePath(location.pathname)) return;
    if (MP.hasDeliveryMethodParam(location.search)) return;
    const next = MP.withLocalPickupParam(location.href);
    if (next === location.href || next === lastDeliveryHref) return;
    lastDeliveryHref = next;
    const key = 'cfMpDelivery:' + location.pathname + location.search;
    try {
      if (!sessionStorage.getItem(key)) {
        sessionStorage.setItem(key, '1');
        location.replace(next);
        return;
      }
    } catch (e) { /* private mode / no sessionStorage */ }
    applyingDelivery = true;
    try { history.replaceState(history.state, '', next); } catch (e) { /* ignore */ }
    applyingDelivery = false;
  }
  function hookMarketplaceNav() {
    if (deliveryHooked) return;
    deliveryHooked = true;
    const wrap = (fn) => function () {
      const ret = fn.apply(this, arguments);
      try { applyDeliveryFilter(); scanMarketplace(); } catch (e) { /* ignore */ }
      return ret;
    };
    try {
      history.pushState = wrap(history.pushState);
      history.replaceState = wrap(history.replaceState);
    } catch (e) { /* ignore */ }
    window.addEventListener('popstate', () => { applyDeliveryFilter(); scanMarketplace(); });
  }

  function fullScan() {
    if (!opts.enabled) return;
    stats.scans++;
    try { collectUnits(); } catch (e) { /* ignore */ }
    try { scanFeed(); } catch (e) { dbg('[Clear Feed] feed scan error', e); }
    try { scanRail(); } catch (e) { dbg('[Clear Feed] rail scan error', e); }
    try { settleUnits(); } catch (e) { dbg('[Clear Feed] settle error', e); }
    try { scanMarketplace(); } catch (e) { dbg('[Clear Feed] marketplace scan error', e); }
  }

  // ---- Per-post release: reveal a pre-hidden post once it is known not to be an ad ----
  const firstSeen = new WeakMap();
  const onScreen = new WeakMap();
  const io = ('IntersectionObserver' in window) ? new IntersectionObserver((entries) => {
    for (const e of entries) if (e.isIntersecting && !onScreen.has(e.target)) { onScreen.set(e.target, performance.now()); io.unobserve(e.target); }
  }) : null;
  const pendingUnits = new Set();
  const TIME_RE = /(\bago\b|just now|yesterday|today|tomorrow|^\d+\s*(s|m|h|d|w|y|mo|min|mins|hr|hrs|sec|secs)$|\b(second|minute|hour|day|week|month|year)s?\b|\bat \d|\b(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.? \d|\b(monday|tuesday|wednesday|thursday|friday|saturday|sunday)\b|\d{1,2}:\d{2})/;
  function markOk(u, how) {
    if (u.dataset.fcOk) return;
    u.dataset.fcOk = how;
    pendingUnits.delete(u);
    if (how === 'label') stats.okLabel++; else if (how === 'noheader') stats.okNoHeader++; else stats.okTimeout++;
    if (how === 'timeout') dbg('[Clear Feed] safety reveal after ' + MAX_WAIT_MS + ' ms:', pageNameOf(u));
  }
  // The post's date line has resolved to a readable time ("3h", "a day ago"...), so it is not an ad.
  function hasTimeLabel(u) {
    const ur = u.getBoundingClientRect();
    for (const el of u.querySelectorAll('[aria-labelledby], a[role="link"], a[href="#"]')) {
      if (el.closest('[data-ad-rendering-role="profile_name"], h2, h3, h4')) continue;
      const r = el.getBoundingClientRect();
      if (!r.height || r.height > 60 || r.top - ur.top > HEADER_PX || r.top < ur.top - 5) continue;
      for (const { text } of labelTexts(el)) {
        if (AD_LABELS.has(text)) return false;
        if (TIME_RE.test(text)) return true;
      }
    }
    return false;
  }
  // Reels / Stories trays have no post header and never carry an ad label.
  function isTray(u) {
    if (u.querySelector('[data-ad-rendering-role="profile_name"], h4')) return false;
    return !!u.querySelector('a[href*="/reel/"], a[href*="/reels/"], a[href*="/stories/"]');
  }
  function collectUnits() {
    const now = performance.now();
    for (const u of document.querySelectorAll(PRE_SEL)) {
      if (u.dataset.fcOk || u.dataset.fchidden) continue;
      if (u.closest('[role="dialog"]')) continue;
      if (!firstSeen.has(u)) { firstSeen.set(u, now); if (io) io.observe(u); }
      if (PREHIDE) pendingUnits.add(u);
    }
  }
  function settleUnits() {
    collectUnits();
    if (!PREHIDE) return;
    const now = performance.now();
    for (const u of Array.from(pendingUnits)) {
      if (!u.isConnected || u.dataset.fcOk) { pendingUnits.delete(u); continue; }
      if (u.closest('[data-fchidden]')) { pendingUnits.delete(u); continue; }
      for (const el of u.querySelectorAll(LIGHT_SEL)) { try { checkEl(el); } catch (e) { /* ignore */ } }
      if (u.closest('[data-fchidden]')) { pendingUnits.delete(u); continue; }
      const age = now - (firstSeen.get(u) || now);
      if (hasTimeLabel(u)) markOk(u, 'label');
      else if (age >= NOHEADER_MS && isTray(u)) markOk(u, 'noheader');
      else if (age >= MAX_WAIT_MS) markOk(u, 'timeout');
    }
  }
  setInterval(() => { if (pendingUnits.size) { try { settleUnits(); } catch (e) { /* ignore */ } } }, 100);
  // Global failsafe: if Facebook's markup changed and nothing was classified, stop pre-hiding.
  stats.prehide = PREHIDE;
  if (PREHIDE) setTimeout(function failsafe() {
    if (!document.body) { setTimeout(failsafe, 1000); return; }
    if (stats.okLabel + stats.ads + stats.suggested === 0 && (stats.okTimeout + stats.okNoHeader + pendingUnits.size) > 0) {
      document.documentElement.classList.remove('fc-prehide');
      console.log('[Clear Feed] pre-hide disabled: no post could be classified in ' + FAILSAFE_MS / 1000 + ' s');
    }
  }, FAILSAFE_MS);

  // ---- Fast path: process only what changed, on the next animation frame ----
  const pending = new Set();   // candidate elements to check
  let pendingRail = false, rafId = 0;
  const cssEsc = (s) => (window.CSS && CSS.escape) ? CSS.escape(s) : s.replace(/["\\]/g, '\\$&');

  function queueCandidates(node) {
    if (!node || node.nodeType !== 1) return;
    if (node.matches(CAND_SEL)) pending.add(node);
    const link = node.closest(LINKISH);
    if (link) pending.add(link);
    if (node.childElementCount) for (const c of node.querySelectorAll(CAND_SEL)) pending.add(c);
  }
  // A hidden label target or SVG symbol (by id) changed or appeared: walk backward up any
  // multi-hop <use> chain and queue every referrer (including the feed post's <use> and link).
  function queueReferrers(node) {
    const queue = [];
    const seen = new Set();
    const pushAncestors = (el) => {
      for (let n = el, i = 0; n && n.nodeType === 1 && i < 6; n = n.parentElement, i++) {
        if (n.id && !seen.has(n.id)) { seen.add(n.id); queue.push(n.id); }
      }
    };
    pushAncestors(node);
    let steps = 0;
    while (queue.length && steps++ < MAX_USE_HOPS) {
      const rawId = queue.shift();
      const id = cssEsc(rawId);
      const refs = document.querySelectorAll('[aria-labelledby~="' + id + '"], use[href="#' + id + '"], use[*|href="#' + id + '"]');
      for (const r of refs) {
        pending.add(r);
        const l = r.closest(LINKISH);
        if (l) pending.add(l);
        if (r.tagName.toLowerCase() === 'use') pushAncestors(r.parentElement);
      }
    }
  }
  function flush() {
    rafId = 0;
    if (!opts.enabled) { pending.clear(); pendingRail = false; return; }
    try { collectUnits(); } catch (e) { /* ignore */ }   // record arrival time before checking
    const items = Array.from(pending); pending.clear();
    if (items.length > 4000) { fullScan(); return; }
    for (const el of items) { try { checkEl(el); } catch (e) { /* ignore */ } }
    if (pendingRail) { pendingRail = false; try { scanRail(); } catch (e) { /* ignore */ } }
    if (PREHIDE && (pendingUnits.size || document.querySelector(PRE_SEL + ':not([data-fc-ok]):not([data-fchidden])'))) {
      const now = performance.now();
      if (now - lastSettle > 50) { lastSettle = now; try { settleUnits(); } catch (e) { /* ignore */ } }
    }
  }
  let lastSettle = 0;
  function kick() { if (!rafId) rafId = requestAnimationFrame(flush); }
  // Background tabs don't run rAF; make sure work still happens.
  setInterval(() => { if (rafId && document.hidden) { cancelAnimationFrame(rafId); flush(); } }, 1000);

  let genTimer = 0;
  function bumpStyles() {
    if (genTimer) return;
    genTimer = setTimeout(() => { genTimer = 0; stats.styleGen++; fullScan(); }, 50);
  }
  document.addEventListener('load', (e) => { if (e.target && e.target.tagName === 'LINK') bumpStyles(); }, true);
  document.addEventListener('DOMContentLoaded', bumpStyles, { once: true });
  window.addEventListener('load', bumpStyles, { once: true });

  new MutationObserver((records) => {
    for (const m of records) {
      const t = m.target;
      if (m.type === 'childList') {
        for (const n of m.addedNodes) {
          if (n.nodeType === 1 && (n.tagName === 'STYLE' || (n.tagName === 'LINK' && /stylesheet/i.test(n.rel || '')))) bumpStyles();
          if (n.nodeType === 1) {
            if (n.closest && n.closest('[role="complementary"]')) pendingRail = true;
            queueCandidates(n);
            if (n.id || n.querySelector('[id]')) {
              snapshotIds(n);
              queueReferrers(n);
              for (const c of n.querySelectorAll('[id]')) queueReferrers(c);
            }
          } else if (n.nodeType === 3 && t.nodeType === 1) {
            snapshotIds(t); queueCandidates(t); queueReferrers(t);
          }
        }
        for (const n of m.removedNodes) {
          if (n.nodeType === 1 && (n.id || n.querySelector('[id]'))) snapshotIds(n);
        }
        if (t.nodeType === 1 && m.addedNodes.length) { const l = t.closest(LINKISH); if (l) pending.add(l); }
      } else if (m.type === 'characterData') {
        const p = t.parentElement;
        if (p) { snapshotIds(p); queueCandidates(p); queueReferrers(p); }
      } else if (m.type === 'attributes') {
        if (m.attributeName === 'id' || m.attributeName === 'href' || m.attributeName === 'xlink:href') {
          snapshotIds(t); queueCandidates(t); queueReferrers(t);
        } else {
          queueCandidates(t);
        }
      }
    }
    // Small batches are checked right here (before the browser paints); big ones on the next frame.
    if (pending.size && pending.size <= 1500) { if (rafId) { cancelAnimationFrame(rafId); rafId = 0; } flush(); }
    else if (pending.size || pendingRail) kick();
    burst();
  }).observe(document.documentElement, {
    childList: true, subtree: true, characterData: true,
    attributes: true, attributeFilter: ['aria-labelledby', 'aria-label', 'href', 'xlink:href', 'id']
  });

  // ---- Safety net: full rescans every 500 ms for 3 s after activity, then every 2 s ----
  let burstUntil = 0, nextFull = 0;
  function burst() { burstUntil = Date.now() + 3000; }
  setInterval(() => {
    const now = Date.now();
    const gap = now < burstUntil ? 500 : 2000;
    if (now >= nextFull) { nextFull = now + gap; fullScan(); }
  }, 250);
  window.addEventListener('scroll', burst, { passive: true });
  fullScan();
  // document-start: run again as soon as <body> and then the DOM are ready.
  if (!document.body) {
    const bodyWait = new MutationObserver(() => { if (document.body) { bodyWait.disconnect(); fullScan(); } });
    bodyWait.observe(document.documentElement, { childList: true });
  }
  document.addEventListener('DOMContentLoaded', fullScan, { once: true });
  window.addEventListener('load', fullScan, { once: true });

  // ================= Diagnostics (do not affect hiding) =================
  const trunc = (v, n) => { v = v == null ? '' : String(v); return v.length > n ? v.slice(0, n) + '…' : v; };
  const inView = (r) => r.bottom > 0 && r.top < innerHeight && r.height > 0;

  // Same post-finding as feedUnitOf, but also says which method matched.
  function unitWithMethod(el) {
    const tries = [
      ['data-pagelet', () => el.closest('[data-pagelet^="FeedUnit"]')],
      ['aria-posinset', () => el.closest('[aria-posinset]')],
    ];
    for (const [m, f] of tries) { const u = f(); if (u) return { unit: u, method: m }; }
    const u = feedUnitOf(el);
    if (u) return { unit: u, method: u.closest('[role="feed"]') ? 'role=feed/article' : (u.matches('[role="article"]') ? 'role=article' : 'sibling-width') };
    return { unit: null, method: 'none' };
  }

  // Why checkEl would (not) hide this element's post. Mirrors checkEl without side effects.
  function explain(el) {
    if (el.closest('[data-fchidden]')) return 'already hidden';
    if (el.closest('[role="dialog"]')) return 'rejected: inside dialog';
    if (outsideFeedChrome(el)) return 'rejected: rail/banner';
    const tag = el.tagName.toLowerCase();
    if (tag === 'span' && !el.hasAttribute('aria-labelledby') && norm(el.textContent).length > 30) return 'rejected: span text > 30 chars';
    const box = (tag === 'use' || tag === 'text') ? (el.closest('svg') || el) : el;
    const r = box.getBoundingClientRect();
    const cached = cache.get(el) === signature(el, r) ? ' (cached as not-ad)' : '';
    if (r.height === 0) return 'rejected: height 0 (not laid out)' + cached;
    if (r.height > 60) return 'rejected: taller than 60px' + cached;
    const hit = classifyLabel(el);
    if (!hit) return labelTexts(el).length ? 'rejected: text is not Ad/Sponsored' + cached : 'rejected: no label text found yet';
    if (hit.why === 'ad' && tag === 'span' && !el.hasAttribute('aria-labelledby') && !el.closest(LINKISH)) return 'rejected: bare span not in link (' + hit.via + ')';
    const unit = feedUnitOf(el);
    if (!unit) return 'MATCH ' + hit.via + ' but rejected: post container not found';
    const ur = unit.getBoundingClientRect();
    if (r.top - ur.top > HEADER_PX || r.top < ur.top - 5) return 'MATCH ' + hit.via + ' but rejected: not in header (top ' + Math.round(r.top - ur.top) + 'px)';
    return 'WOULD HIDE (' + hit.why + ') via ' + hit.via;
  }

  function describe(el, unitTop) {
    const tag = el.tagName.toLowerCase();
    const box = (tag === 'use' || tag === 'text') ? (el.closest('svg') || el) : el;
    const r = box.getBoundingClientRect();
    const lb = el.getAttribute('aria-labelledby') || '';
    const lbTexts = lb ? lb.split(/\s+/).map(id => { const t = id && document.getElementById(id); const c = !t && id && idTextCache.get(id); return id + '=' + (t ? JSON.stringify(trunc(t.textContent, 60)) : (c ? '(cached:' + JSON.stringify(trunc(c, 60)) + ')' : '(missing)')); }).join('; ') : '';
    const uses = tag === 'use' ? [el] : Array.from(el.querySelectorAll('use'));
    const useInfo = uses.slice(0, 3).map(u => {
      const ref = u.getAttribute('href') || u.getAttribute('xlink:href') || u.getAttributeNS('http://www.w3.org/1999/xlink', 'href') || (u.href && u.href.baseVal) || '';
      const info = resolveUseInfo(u);
      if (info.target) return ref + '=' + JSON.stringify(trunc(info.text, 60)) + '<' + info.target.tagName.toLowerCase() + '>(' + info.hops + 'h)';
      if (info.text) return ref + '=(cached:' + JSON.stringify(trunc(info.text, 60)) + ',' + info.hops + 'h)';
      return ref + '=(' + info.reason + (info.id ? ' #' + info.id : '') + ' @' + info.hops + 'h)';
    }).join('; ');
    const svgTexts = Array.from(el.querySelectorAll ? el.querySelectorAll('text') : []).slice(0, 3).map(t => trunc(svgText(t), 40)).join('; ');
    let vis = ''; try { vis = visibleText(el); } catch (e) { vis = '(err)'; }
    let painted = ''; try { painted = geomText(box); } catch (e) { painted = '(err)'; }
    const wantHtml = tag === 'use' || el.hasAttribute('aria-labelledby') || el.querySelector('use, [aria-labelledby]') || /[\u034f]/.test(el.textContent || '');
    let targetHtml = '';
    if (lb) for (const id of lb.split(/\s+/)) { const t = id && document.getElementById(id); if (t) targetHtml += trunc(t.outerHTML, 600) + ' '; }
    for (const u of uses.slice(0, 2)) { const t = resolveUse(u); if (t) targetHtml += trunc(t.outerHTML, 600) + ' '; }
    return {
      tag: tag + (el.getAttribute('role') ? '[role=' + el.getAttribute('role') + ']' : ''),
      visible: trunc(vis, 60),
      norm: trunc(core(norm(vis)), 60),
      ariaLabel: trunc(el.getAttribute('aria-label'), 60),
      labelledby: trunc(lbTexts, 200),
      svgUse: trunc(useInfo, 200),
      svgText: svgTexts,
      painted: trunc(painted, 60),
      paintedNorm: trunc(core(norm(painted)), 60),
      href: trunc(el.getAttribute('href'), 120),
      top: Math.round(r.top - unitTop),
      height: Math.round(r.height),
      verdict: explain(el),
      html: wantHtml ? trunc(el.outerHTML.replace(/\s+/g, ' '), 1500) : '',
      targetHtml: trunc(targetHtml, 1200),
    };
  }

  // Find feed-post-like containers in the viewport.
  function postsInView(filter) {
    const root = document.querySelector('[role="main"]') || document.body;
    const found = new Map(); // unit -> method
    const want = filter ? String(filter).toLowerCase() : '';
    const add = (u, m) => {
      if (!u || found.has(u)) return;
      if (want) { if (pageNameOf(u).toLowerCase().includes(want) || (u.textContent || '').slice(0, 400).toLowerCase().includes(want)) found.set(u, m); return; }
      const r = u.getBoundingClientRect(); if (inView(r)) found.set(u, m);
    };
    for (const el of root.querySelectorAll('[data-pagelet^="FeedUnit"], [aria-posinset], [role="feed"] > *, [role="article"], [data-ad-rendering-role="profile_name"]')) {
      const { unit, method } = unitWithMethod(el); add(unit, method);
    }
    // Fallback: any page/profile link whose top is in the viewport.
    for (const a of root.querySelectorAll('h2 a, h3 a, h4 a, strong a, a[role="link"]')) {
      const r = a.getBoundingClientRect();
      if (want || !inView(r) || r.height > 60 || !norm(a.textContent)) continue;
      const { unit, method } = unitWithMethod(a);
      if (unit) { add(unit, method); continue; }
      let n = a;
      while (n.parentElement && n.parentElement !== root && !(n.offsetHeight >= 250 && n.offsetWidth >= 400)) n = n.parentElement;
      if (n !== root) add(n, 'fallback-climb');
    }
    // Drop containers nested inside another found container.
    const units = Array.from(found.keys());
    return units.filter(u => !units.some(o => o !== u && o.contains(u))).map(u => ({ unit: u, method: found.get(u) }));
  }

  function pageNameOf(unit) {
    const h = unit.querySelector('h2 a, h3 a, h4 a, strong a, h2, h3, h4, strong');
    if (h && norm(h.textContent)) return trunc(h.textContent.trim(), 60);
    for (const a of unit.querySelectorAll('a')) { const t = (a.textContent || '').trim(); if (t) return trunc(t, 60); }
    return '';
  }

  // deanAdWhy()            -> posts on screen
  // deanAdWhy('Nuggal')    -> every post on the page whose name/header contains that text (even if hidden or scrolled away)
  function buildReport(filter) {
    const posts = [], labels = [];
    const list = postsInView(filter);
    list.forEach(({ unit, method }, i) => {
      // Temporarily reveal hidden posts so their geometry can be measured.
      const wasHidden = unit.dataset.fchidden;
      if (wasHidden) unit.style.removeProperty('display');
      const ur = unit.getBoundingClientRect();
      const name = pageNameOf(unit);
      const cands = [];
      for (const el of unit.querySelectorAll(CAND_SEL)) {
        const box = (el.tagName.toLowerCase() === 'use' || el.tagName.toLowerCase() === 'text') ? (el.closest('svg') || el) : el;
        const r = box.getBoundingClientRect();
        if (r.top - ur.top > HEADER_PX || r.top < ur.top - 5) continue;   // header region only
        if (el.tagName === 'SPAN' && !el.hasAttribute('aria-labelledby') && !norm(el.textContent)) continue;
        cands.push(Object.assign({ post: i, page: name }, describe(el, ur.top)));
        if (cands.length >= 40) break;
      }
      const hits = cands.filter(c => /^WOULD HIDE|^MATCH/.test(c.verdict));
      const verdict = unit.dataset.fchidden ? 'HIDDEN (' + unit.dataset.fchidden + ')' :
        hits.length ? hits[0].verdict : 'NOT AD: no header label matched Ad/Sponsored';
      // Header snippet (structure only, trimmed) to help tune the script.
      const hl = unit.querySelector('h2, h3, h4, strong');
      let snip = '';
      if (hl) { let n = hl; for (let k = 0; k < 4 && n.parentElement && n.parentElement !== unit; k++) n = n.parentElement; snip = trunc(n.outerHTML.replace(/\s+/g, ' '), 2500); }
      if (wasHidden) applyOne(unit);
      posts.push({ post: i, page: name, finder: method, tag: unit.tagName.toLowerCase(), top: Math.round(ur.top), height: Math.round(ur.height), candidates: cands.length, verdict, headerHtml: snip });
      labels.push(...cands);
    });
    return { version: '1.6.2', filter: filter || null, url: location.pathname, when: new Date().toISOString(), viewport: [innerWidth, innerHeight], stats, posts, labels };
  }

  // ---- Extension glue: settings, counters, popup messages ----
  let totalPending = 0, totalTimer = 0;
  function bumpTotal() {
    totalPending++;
    if (totalTimer) return;
    totalTimer = setTimeout(() => {
      totalTimer = 0;
      const n = totalPending; totalPending = 0;
      try {
        chrome.storage.local.get({ totalAds: 0 }, (v) => { chrome.storage.local.set({ totalAds: (v.totalAds || 0) + n }); });
      } catch (e) { /* extension reloaded */ }
    }, 1500);
  }
  let optsLoaded = false;
  function clearMarketplaceHides() {
    for (const u of document.querySelectorAll('[data-fchidden="marketplace-shipped"], [data-fchidden="marketplace-ad"]')) {
      delete u.dataset.fchidden;
      u.style.removeProperty('display');
    }
  }
  function setOpts(v) {
    const wasOn = opts.enabled;
    const wasMp = opts.hideMarketplaceShipped;
    const wasStates = opts.marketplaceAllowedStates;
    const first = !optsLoaded; optsLoaded = true;
    for (const k of Object.keys(opts)) {
      if (typeof v[k] === 'boolean' || typeof v[k] === 'string') opts[k] = v[k];
    }
    applyAll();
    // Turned off before the settings loaded: whatever was caught in that moment doesn't count.
    if (first && !opts.enabled) {
      for (const u of document.querySelectorAll('[data-fchidden]')) { delete u.dataset.fchidden; u.style.removeProperty('display'); }
      cache = new WeakMap(); structCache = new WeakMap();
      stats.ads = stats.suggested = stats.rail = stats.marketplace = 0; totalPending = 0;
    }
    hookMarketplaceNav();
    if (opts.enabled && opts.hideMarketplaceShipped) applyDeliveryFilter();
    const statesChanged = opts.marketplaceAllowedStates !== wasStates;
    if (opts.enabled && !wasOn) fullScan();
    else if (opts.enabled && (statesChanged || (opts.hideMarketplaceShipped && !wasMp))) {
      if (statesChanged) clearMarketplaceHides();
      scanMarketplace();
      applyDeliveryFilter();
    }
  }
  try {
    chrome.storage.local.get({ enabled: true, hideSuggested: true, hideRail: true, hideMarketplaceShipped: true, marketplaceAllowedStates: '', debug: false }, setOpts);
    chrome.storage.onChanged.addListener((ch, area) => {
      if (area !== 'local') return;
      const v = {};
      for (const k of Object.keys(opts)) if (Object.prototype.hasOwnProperty.call(ch, k)) v[k] = ch[k].newValue;
      if (Object.keys(v).length) setOpts(v);
    });
    chrome.runtime.onMessage.addListener((msg, sender, reply) => {
      if (!msg || sender.id !== chrome.runtime.id) return;
      if (msg.type === 'fc-stats') reply({ ads: stats.ads, suggested: stats.suggested, rail: stats.rail, marketplace: stats.marketplace, enabled: opts.enabled });
      else if (msg.type === 'fc-report') { try { reply(buildReport(msg.filter || '')); } catch (e) { reply({ error: String(e) }); } }
    });
  } catch (e) { /* not running as an extension (tests) */ }
  hookMarketplaceNav();
  dbg('[Clear Feed] v1.6.2 started');
  }
  if (document.documentElement) main();
  else {
    const mo = new MutationObserver(() => { if (document.documentElement) { mo.disconnect(); main(); } });
    mo.observe(document, { childList: true });
  }
})();
