"use strict";
// All arithmetic and charts come from the Rust library through /api/plan.
// This file only collects inputs and places the results.

const $ = (selector) => document.querySelector(selector);
const el = (tag, props = {}, ...children) => {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children);
  return node;
};
const short = new Intl.NumberFormat("en", { notation: "compact", maximumFractionDigits: 1 });

// Business controls. Logarithmic sliders move over orders of magnitude.
const SIMPLE = [
  { key: "users", label: "People who can use it", min: 10, max: 1000000, log: true, show: (v) => short.format(v) },
  { key: "requests_per_user_day", label: "Questions per person per day", min: 1, max: 500, log: true, show: (v) => Math.round(v) },
  { key: "output_tokens", label: "Answer length", min: 20, max: 4000, log: true, show: (v) => `~${Math.round(v * 0.75)} words` },
  { key: "monthly_growth", label: "Monthly growth in users", min: 0, max: 0.2, step: 0.01, show: (v) => `${Math.round(v * 100)}%` },
];
const QUALITY = [["llm-4b", "Simple tasks (4B)"], ["llm-8b", "Basic (8B)"], ["llm-32b", "Standard (32B)"], ["llm-70b", "Advanced (70B)"]];

// Every other parameter, for technical users.
const EXPERT = [
  ["input_tokens", "Prompt tokens per request"], ["output_tokens", "Answer tokens per request"],
  ["active_share", "Share of users active daily (0-1)"], ["active_hours", "Active hours per day"],
  ["days_per_month", "Days per month"], ["peak_factor", "Peak / average traffic"],
  ["horizon_months", "Planning horizon (months)"], ["max_ttft_s", "Max seconds to first token (p95)"],
  ["min_tokens_per_s", "Min tokens/s per user"],
  ["quant", "Weight precision", ["fp16", "int8", "int4"]],
  ["gpu", "GPU", ["auto", "l4", "l40s", "a100", "h100", "h200", "rx9070xt"]],
  ["api_tier", "API tier", ["auto", "small", "mid", "frontier"]],
  ["high_availability", "Spare replica (N+1)", "bool"],
  ["target_utilization", "Target GPU load (0-1)"], ["max_batch", "Max batch per replica"],
  ["api_input_usd_per_m", "API $ per M input tokens", "optional"],
  ["api_output_usd_per_m", "API $ per M output tokens", "optional"],
  ["api_tpm_limit", "API tokens/minute limit", "optional"],
  ["gpu_price_usd", "GPU price $", "optional"], ["amortization_months", "Amortization (months)"],
  ["server_overhead", "Server cost as share of GPU price"], ["kwh_usd", "Electricity $/kWh"],
  ["pue", "Datacenter PUE"], ["ops_usd_month", "Operations $/month"],
  ["measured_tokens_per_s", "Measured tokens/s per replica", "optional"],
  ["measured_concurrency", "Measured concurrency", "optional"],
  ["measured_ttft_s", "Measured p95 first token (s)", "optional"],
];

let meta;
let inputs;
let timer;
let sequence = 0;

const toSlider = (c, v) => (c.log ? Math.round((1000 * Math.log(v / c.min)) / Math.log(c.max / c.min)) : v);
const fromSlider = (c, s) => {
  if (!c.log) return Number(s);
  const v = c.min * (c.max / c.min) ** (s / 1000);
  // Keep two significant digits so values read naturally.
  const unit = 10 ** Math.max(0, Math.floor(Math.log10(v)) - 1);
  return Math.round(v / unit) * unit;
};

function buildControls() {
  const simple = $("#simple");
  simple.replaceChildren();
  for (const c of SIMPLE) {
    const out = el("output", { textContent: c.show(inputs[c.key]) });
    const range = el("input", {
      type: "range", name: c.key,
      min: c.log ? 0 : c.min, max: c.log ? 1000 : c.max, step: c.step || 1,
      value: toSlider(c, inputs[c.key]),
    });
    fill(range);
    // Announce the value, not the slider position.
    range.setAttribute("aria-valuetext", c.show(inputs[c.key]));
    range.addEventListener("input", () => {
      fill(range);
      inputs[c.key] = fromSlider(c, range.value);
      out.textContent = c.show(inputs[c.key]);
      range.setAttribute("aria-valuetext", out.textContent);
      const expert = $(`#expert [name="${c.key}"]`);
      if (expert) expert.value = inputs[c.key];
      update();
    });
    simple.append(el("label", { className: "field" }, el("span", {}, c.label, out), range));
  }
  const quality = el("select", { name: "model" }, ...QUALITY.map(([value, text]) => el("option", { value, textContent: text })));
  quality.value = inputs.model;
  quality.addEventListener("change", () => { inputs.model = quality.value; update(); });
  simple.append(el("label", { className: "field" }, el("span", {}, "Answer quality needed"), quality));
  const stay = el("input", { type: "checkbox", name: "data_must_stay", checked: inputs.data_must_stay });
  stay.addEventListener("change", () => { inputs.data_must_stay = stay.checked; update(); });
  simple.append(el("label", { className: "check" }, stay, "Data must stay on our own servers"));

  const expert = $("#expert");
  expert.replaceChildren();
  for (const [key, label, kind] of EXPERT) {
    let control;
    if (Array.isArray(kind)) {
      control = el("select", { name: key }, ...kind.map((value) => el("option", { value, textContent: value })));
      control.value = inputs[key];
    } else if (kind === "bool") {
      control = el("input", { type: "checkbox", name: key, checked: inputs[key] });
    } else {
      control = el("input", { type: "number", name: key, step: "any", min: 0, value: inputs[key] ?? "", placeholder: kind === "optional" ? "default" : "" });
    }
    control.addEventListener("change", () => {
      if (kind === "bool") inputs[key] = control.checked;
      else if (Array.isArray(kind)) inputs[key] = control.value;
      else if (control.value === "") {
        if (kind !== "optional") { control.value = inputs[key]; return; }
        inputs[key] = null;
      } else inputs[key] = Number(control.value);
      const slider = SIMPLE.find((c) => c.key === key);
      if (slider) {
        const range = $(`#simple [name="${key}"]`);
        range.value = toSlider(slider, inputs[key]);
        fill(range);
        range.parentElement.querySelector("output").textContent = slider.show(inputs[key]);
        range.setAttribute("aria-valuetext", slider.show(inputs[key]));
      }
      update();
    });
    expert.append(el("label", { className: kind === "bool" ? "check" : "field" },
      ...(kind === "bool" ? [control, label] : [el("span", {}, label), control])));
  }
}

// Paint the filled part of a slider track.
const fill = (range) => range.style.setProperty("--fill", `${(100 * (range.value - range.min)) / (range.max - range.min)}%`);

function selectPreset(preset) {
  $("#blurb").textContent = preset.blurb;
  inputs = structuredClone(preset.inputs);
  for (const button of $("#presets").children) {
    const active = button.dataset.id === preset.id;
    button.setAttribute("aria-pressed", String(active));
    // Keep the chosen tab visible when the row scrolls, without moving the page.
    const nav = button.parentElement;
    if (active) nav.scrollLeft = button.offsetLeft - nav.offsetLeft - (nav.clientWidth - button.offsetWidth) / 2;
  }
  history.replaceState(null, "", `#${preset.id}`);
  buildControls();
  update(0);
}

const post = (url) => fetch(url, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(inputs) });

async function failure(response) {
  const text = await response.text();
  try { return JSON.parse(text).error; } catch { return text; }
}

function update(delay = 120) {
  clearTimeout(timer);
  for (const node of document.querySelectorAll(".result")) node.classList.add("stale");
  timer = setTimeout(async () => {
    const mine = ++sequence;
    let data;
    let problem;
    try {
      const response = await post("/api/plan");
      if (response.ok) data = await response.json();
      else problem = await failure(response);
    } catch {
      problem = "Pulse Studio is not reachable. Is `pulse studio` still running?";
    }
    if (mine !== sequence) return;
    report(problem);
    for (const node of document.querySelectorAll(".result")) {
      node.classList.remove("stale");
      node.hidden = !data;
    }
    if (data) render(data);
  }, delay);
}

// Show a problem at the top and beside the technical field it names.
function report(problem) {
  $("#error").hidden = !problem;
  $("#error").textContent = problem || "";
  for (const node of document.querySelectorAll(".field-error")) node.remove();
  for (const node of document.querySelectorAll("[aria-invalid]")) node.removeAttribute("aria-invalid");
  const name = problem && EXPERT.map(([key]) => key).find((key) => new RegExp(`\\b${key}\\b`).test(problem));
  const field = name && $(`#expert [name="${name}"]`);
  if (!field) return;
  $("#advanced").open = true;
  field.setAttribute("aria-invalid", "true");
  field.closest("label").append(el("span", { className: "field-error", textContent: problem }));
}

const list = (node, items) => node.replaceChildren(...items.map((textContent) => el("li", { textContent })));

function card(option, choice, months) {
  const best = option.key === choice;
  const badge = best ? "Recommended" : option.blocked ? "Not viable" : "Alternative";
  return el("article", { className: `option ${option.key}${best ? " best" : ""}${option.blocked ? " blocked" : ""}` },
    el("p", { className: "badge", textContent: badge }),
    el("h3", {}, option.name, el("span", { textContent: option.tag })),
    el("p", { className: "total" }, el("b", { textContent: option.total }), ` over ${months} months`),
    el("dl", {}, ...option.rows.flatMap(([term, value]) => [el("dt", { textContent: term }), el("dd", { textContent: value })])),
    el("p", { className: "why", textContent: option.blocked || "" }));
}

function render({ plan, verdict, comparison, workings, command, charts, scale }) {
  $("#scale").replaceChildren(
    el("caption", { textContent: "Monthly cost, requests in flight and GPUs by number of users" }),
    el("tr", {}, ...["Users", "API", "Own GPUs", "API in flight", "Own in flight", "GPUs"].map((textContent) => el("th", { scope: "col", textContent }))),
    ...scale.map((row) => el("tr", {}, ...row.map((textContent) => el("td", { textContent })))),
  );
  $("#headline").textContent = plan.headline;
  $("#verdict").dataset.choice = plan.choice;
  $("#delta").textContent = verdict.delta || "";
  list($("#reasons"), plan.reasons);
  $("#options").replaceChildren(...verdict.options.map((o) => card(o, plan.choice, verdict.months)));

  $("#comparison").replaceChildren(
    el("tr", {}, el("th"), el("th", { scope: "col", textContent: "Hosted API" }), el("th", { scope: "col", textContent: "Own GPUs" })),
    ...comparison.map((row) => el("tr", {}, ...row.map((textContent) => el("td", { textContent })))),
  );
  $("#caveat").hidden = !plan.caveat;
  $("#caveat").textContent = plan.caveat || "";
  // Chart markup is generated and escaped by the local Pulse server.
  $("#charts").replaceChildren(...charts.map((c) => el("figure", { className: c.id, innerHTML: c.svg })));
  for (const title of document.querySelectorAll("#charts title")) title.remove();

  list($("#bottlenecks"), plan.bottlenecks.length ? plan.bottlenecks : ["Nothing significant at this scale."]);
  list($("#workings"), workings);
  $("#command").textContent = command;
}

document.addEventListener("pointermove", (event) => {
  const tip = $("#tip");
  const text = event.target.dataset?.tip;
  tip.hidden = !text;
  if (!text) return;
  tip.textContent = text;
  tip.style.left = `${Math.min(event.clientX + 12, window.innerWidth - tip.offsetWidth - 8)}px`;
  tip.style.top = `${event.clientY + 14}px`;
});

for (const button of document.querySelectorAll("[data-export]")) {
  button.addEventListener("click", async () => {
    const format = button.dataset.export;
    button.disabled = true;
    const response = await post(`/api/export?format=${format}`).catch(() => null);
    button.disabled = false;
    if (!response?.ok) return report(response ? await failure(response) : "Export failed: Pulse Studio is not reachable.");
    const link = el("a", { href: URL.createObjectURL(await response.blob()), download: `llm-plan.${format === "markdown" ? "md" : format}` });
    link.click();
    URL.revokeObjectURL(link.href);
  });
}

$("#copy").addEventListener("click", async () => {
  const copied = await navigator.clipboard.writeText($("#command").textContent).then(() => true, () => false);
  $("#copy").textContent = copied ? "Copied" : "Select the command to copy it";
  setTimeout(() => { $("#copy").textContent = "Copy command"; }, 1500);
});

// Section links scroll without replacing the scenario kept in the address.
for (const link of document.querySelectorAll("[data-jump]")) {
  link.addEventListener("click", (event) => {
    event.preventDefault();
    document.getElementById(link.dataset.jump).scrollIntoView({ block: "start" });
  });
}
$(".skip").addEventListener("click", (event) => { event.preventDefault(); $("#headline").focus(); });

$("#controls").addEventListener("submit", (event) => event.preventDefault());

(async () => {
  meta = await (await fetch("/api/meta")).json();
  $("#presets").replaceChildren(...meta.presets.map((preset) => {
    const button = el("button", { type: "button", textContent: preset.title, title: preset.blurb });
    button.dataset.id = preset.id;
    button.addEventListener("click", () => selectPreset(preset));
    return button;
  }));
  selectPreset(meta.presets.find((p) => `#${p.id}` === location.hash) || meta.presets[0]);
})();
