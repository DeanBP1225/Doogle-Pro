'use strict';
// TODO before publishing: put your PayPal.me link here, e.g. 'https://paypal.me/YourName'.
// While it is empty the "Support" link stays hidden.
const DONATION_URL = 'https://paypal.me/deanbp1225';

const DEFAULTS = { enabled: true, hideSuggested: true, hideRail: true, hideMarketplaceShipped: true, marketplaceAllowedStates: '', debug: false, totalAds: 0 };
const $ = (id) => document.getElementById(id);
let tabId = null;

function render(v) {
  for (const k of ['enabled', 'hideSuggested', 'hideRail', 'hideMarketplaceShipped', 'debug']) $(k).checked = !!v[k];
  $('marketplaceAllowedStates').value = v.marketplaceAllowedStates || '';
  $('totalAds').textContent = v.totalAds || 0;
  document.body.classList.toggle('off', !v.enabled);
}

function refreshTab() {
  if (tabId == null) return;
  chrome.tabs.sendMessage(tabId, { type: 'fc-stats' }, (r) => {
    if (chrome.runtime.lastError || !r) {
      $('sessAds').textContent = '–';
      $('tabNote').textContent = 'Open your Facebook feed in this tab to see its count.';
      return;
    }
    $('tabNote').textContent = r.enabled ? '' : 'Paused: hidden posts are shown again.';
    $('sessAds').textContent = r.ads;
    $('sessSugg').textContent = r.suggested ? '(' + r.suggested + ' on this tab)' : '';
    $('sessRail').textContent = r.rail ? '(' + r.rail + ' on this tab)' : '';
    $('sessMarketplace').textContent = r.marketplace ? '(' + r.marketplace + ' on this tab)' : '';
  });
}

chrome.storage.local.get(DEFAULTS, render);
chrome.storage.onChanged.addListener((ch, area) => {
  if (area === 'local') chrome.storage.local.get(DEFAULTS, (v) => { render(v); refreshTab(); });
});
for (const k of ['enabled', 'hideSuggested', 'hideRail', 'hideMarketplaceShipped', 'debug']) {
  $(k).addEventListener('change', () => chrome.storage.local.set({ [k]: $(k).checked }));
}
function saveStates() {
  const raw = ($('marketplaceAllowedStates').value || '').trim();
  chrome.storage.local.set({ marketplaceAllowedStates: raw });
}
$('marketplaceAllowedStates').addEventListener('change', saveStates);
$('marketplaceAllowedStates').addEventListener('blur', saveStates);
$('resetTotal').addEventListener('click', () => chrome.storage.local.set({ totalAds: 0 }));

chrome.tabs.query({ active: true, currentWindow: true }, (tabs) => {
  tabId = tabs && tabs[0] ? tabs[0].id : null;
  refreshTab();
  setInterval(refreshTab, 1000);
});

$('report').addEventListener('click', () => {
  $('reportMsg').textContent = 'Building report…';
  if (tabId == null) { $('reportMsg').textContent = 'No tab.'; return; }
  chrome.tabs.sendMessage(tabId, { type: 'fc-report' }, (r) => {
    if (chrome.runtime.lastError || !r) { $('reportMsg').textContent = 'Open your Facebook feed in this tab first.'; return; }
    const text = JSON.stringify(r, null, 1);
    navigator.clipboard.writeText(text).then(
      () => { $('reportMsg').textContent = 'Copied (' + Math.round(text.length / 1024) + ' KB). Paste it with Ctrl+V.'; },
      () => { $('reportMsg').textContent = 'Could not copy to the clipboard.'; });
  });
});

if (DONATION_URL) { $('support').href = DONATION_URL; $('support').hidden = false; }
