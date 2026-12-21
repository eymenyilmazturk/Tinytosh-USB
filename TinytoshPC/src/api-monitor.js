// Checks every online service the screens depend on. The requests go out from the PC exactly like
// the ones made for the device, so the result is what Tinytosh would get.
const { invoke } = window.__TAURI__.core;

const TIMEOUT_MS = 15000;
const DEFAULT_LOCATION = { latitude: 51.5074, longitude: -0.1278, country_code: "GB", timezone: "Europe/London" };

let place = DEFAULT_LOCATION;

// Uses the location set on the device once its settings are known
export function setMonitorLocation(general) {
  if (general && general.country_code && general.timezone) place = general;
}

const year = () => new Date().getFullYear();
const today = () => new Date().toLocaleDateString("sv"); // local date as YYYY-MM-DD

const ENDPOINTS = [
  { screen: "Location", host: "ip-api.com", request: () => ({ url: "http://ip-api.com/json/" }),
    isValid: d => d.status === "success" },
  { screen: "Calendar", host: "date.nager.at", request: () => ({ url: `https://date.nager.at/api/v3/PublicHolidays/${year()}/${place.country_code}` }),
    isValid: d => Array.isArray(d) && d.length > 0 },
  { screen: "Weather", host: "api.open-meteo.com", request: () => ({ url: `https://api.open-meteo.com/v1/forecast?latitude=${place.latitude}&longitude=${place.longitude}&current=temperature_2m,weather_code` }),
    isValid: d => d.current?.temperature_2m !== undefined },
  { screen: "Air Quality", host: "air-quality-api.open-meteo.com", request: () => ({ url: `https://air-quality-api.open-meteo.com/v1/air-quality?latitude=${place.latitude}&longitude=${place.longitude}&current=pm2_5,pm10` }),
    isValid: d => d.current?.pm10 !== undefined },
  { screen: "Daylight", host: "api.sunrise-sunset.org", request: () => ({ url: `https://api.sunrise-sunset.org/json?lat=${place.latitude}&lng=${place.longitude}&tzid=${place.timezone}` }),
    isValid: d => d.status === "OK" && d.results },
  { screen: "Moon", host: "aa.usno.navy.mil", request: () => ({ url: `https://aa.usno.navy.mil/api/rstt/oneday?date=${today()}&coords=${place.latitude},${place.longitude}&tz=0` }),
    isValid: d => d.properties?.data?.curphase },
  { screen: "ISS Tracker", host: "api.wheretheiss.at", request: () => ({ url: "https://api.wheretheiss.at/v1/satellites/25544" }),
    isValid: d => d.latitude !== undefined },
  { screen: "Flight Radar", host: "opendata.adsb.fi", request: () => ({ url: `https://opendata.adsb.fi/api/v3/lat/${place.latitude}/lon/${place.longitude}/dist/25`, filter: { ac: [{ hex: true }] } }),
    isValid: d => Array.isArray(d.ac) },
  { screen: "Flight Radar", host: "api.adsb.lol (routes)", request: () => ({ url: "https://api.adsb.lol/api/0/routeset", method: "POST", body: JSON.stringify({ planes: [{ callsign: "THY1", lat: 41.0, lng: 28.9 }] }), headers: { "Content-Type": "application/json", Accept: "application/json" } }),
    isValid: d => Array.isArray(d) },
  { screen: "Flight Radar", host: "api.adsbdb.com", request: () => ({ url: "https://api.adsbdb.com/v0/aircraft/4CA87C" }),
    isValid: d => d.response?.aircraft },
  { screen: "Population", host: "api.worldbank.org", request: () => ({ url: "https://api.worldbank.org/v2/country/WLD/indicator/SP.POP.TOTL?format=json&mrnev=1" }),
    isValid: d => Array.isArray(d?.[1]) && d[1].length > 0 },
  { screen: "Stock", host: "query1.finance.yahoo.com", request: () => stock("query1"), isValid: isStock },
  { screen: "Stock", host: "query2.finance.yahoo.com", request: () => stock("query2"), isValid: isStock },
  { screen: "Crypto", host: "api.coinlore.net", request: () => ({ url: "https://api.coinlore.net/api/ticker/?id=90" }),
    isValid: d => d?.[0]?.price_usd !== undefined },
  { screen: "Currency", host: "cdn.jsdelivr.net", request: () => currency("https://cdn.jsdelivr.net/npm/@fawazahmed0/currency-api@latest/v1"), isValid: isCurrency },
  { screen: "Currency", host: "latest.currency-api.pages.dev", request: () => currency("https://latest.currency-api.pages.dev/v1"), isValid: isCurrency },
];

function stock(server) {
  return { url: `https://${server}.finance.yahoo.com/v8/finance/chart/AAPL`, filter: { chart: { result: [{ meta: { regularMarketPrice: true } }] } } };
}
function isStock(d) { return d.chart?.result?.[0]?.meta?.regularMarketPrice !== undefined; }

function currency(base) {
  return { url: `${base}/currencies/usd.min.json`, filter: { usd: { eur: true } } };
}
function isCurrency(d) { return d.usd?.eur !== undefined; }

async function check(endpoint) {
  try {
    const request = { id: 1, method: "GET", timeout_ms: TIMEOUT_MS, ...endpoint.request() };
    const { code, body, ms } = await invoke("check_api", { request });
    if (code === 0) return { ok: false, text: body };
    if (code !== 200) return { ok: false, text: `HTTP ${code} · ${ms} ms` };
    return endpoint.isValid(JSON.parse(body)) ? { ok: true, text: `OK · ${ms} ms` } : { ok: false, text: `Unexpected response · ${ms} ms` };
  } catch (e) {
    return { ok: false, text: String(e.message || e) };
  }
}

const results = ENDPOINTS.map(() => null);
const rows = [];

function renderSummary() {
  const checked = results.filter(r => r);
  const up = checked.filter(r => r.ok).length;
  const time = new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  document.getElementById("api-summary").innerText = `${up}/${checked.length} working · ${time}`;
}

async function runCheck(i) {
  const { button, badge } = rows[i];
  const show = (state, text) => {
    badge.className = "sync-badge api-badge " + state;
    badge.innerHTML = "<span class='sync-dot'></span>";
    badge.appendChild(document.createTextNode(text));
  };
  button.disabled = true;
  show("pending", "Checking…");
  results[i] = await check(ENDPOINTS[i]);
  show(results[i].ok ? "ok" : "error", results[i].text);
  button.disabled = false;
  renderSummary();
}

async function runAll() {
  const all = document.getElementById("api-check-all");
  all.disabled = true;
  await Promise.all(ENDPOINTS.map((_, i) => runCheck(i)));
  all.disabled = false;
}

export function initApiMonitor() {
  const list = document.getElementById("api-list");
  ENDPOINTS.forEach((endpoint, i) => {
    const row = document.createElement("div");
    row.className = "api-row";
    row.innerHTML = "<div class='api-info'><div class='api-screen'></div><div class='api-host'></div><span class='sync-badge api-badge pending'><span class='sync-dot'></span>Not checked</span></div><button type='button' class='btn-secondary'>Check</button>";
    row.querySelector(".api-screen").innerText = endpoint.screen;
    row.querySelector(".api-host").innerText = endpoint.host;
    const button = row.querySelector("button");
    button.addEventListener("click", () => runCheck(i));
    rows.push({ button, badge: row.querySelector(".sync-badge") });
    list.appendChild(row);
  });
  document.getElementById("api-check-all").addEventListener("click", runAll);
}
