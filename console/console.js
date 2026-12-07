// Built from console/*.ts by 'npm run build': don't edit by hand.
"use strict";
(() => {
  // dom.ts
  function h(tag, attributes, ...children) {
    const el = document.createElement(tag);
    for (const [key, value] of Object.entries(attributes ?? {})) {
      if (value == null || value === false) continue;
      if (key.startsWith("on") && typeof value === "function") el.addEventListener(key.slice(2), value);
      else if (key === "class") el.className = String(value);
      else el.setAttribute(key, value === true ? "" : String(value));
    }
    append(el, children);
    return el;
  }
  function append(el, children) {
    for (const child2 of children) {
      if (child2 == null || child2 === false) continue;
      if (Array.isArray(child2)) append(el, child2);
      else el.append(child2 instanceof Node ? child2 : document.createTextNode(String(child2)));
    }
  }
  function fill(el, ...children) {
    el.replaceChildren();
    append(el, children);
  }
  function $(id) {
    const el = document.getElementById(id);
    if (!el) throw new Error(`no #${id} on the page`);
    return el;
  }
  function plural(n, word) {
    return `${n.toLocaleString()} ${word}${n === 1 ? "" : "s"}`;
  }
  function bytes(n) {
    const units = ["B", "KB", "MB", "GB", "TB"];
    let value = n;
    let unit = 0;
    while (value >= 1024 && unit < units.length - 1) {
      value /= 1024;
      unit += 1;
    }
    return unit === 0 ? `${n} B` : `${value.toFixed(1)} ${units[unit]}`;
  }
  function time(ms) {
    return new Date(ms).toLocaleTimeString([], { hour12: false });
  }
  function duration(ms) {
    const s2 = Math.floor(ms / 1e3);
    if (s2 < 60) return `${s2} s`;
    const m = Math.floor(s2 / 60);
    if (m < 60) return `${m} min`;
    const d = Math.floor(m / 1440);
    if (d > 0) return `${d} d ${Math.floor(m % 1440 / 60)} h`;
    return `${Math.floor(m / 60)} h ${m % 60} min`;
  }
  async function copy(text, button2) {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      const area = h("textarea", { style: "position:fixed;opacity:0" }, text);
      document.body.append(area);
      area.select();
      document.execCommand("copy");
      area.remove();
    }
    button2.classList.add("done");
    setTimeout(() => button2.classList.remove("done"), 1400);
  }
  function expanded(value) {
    if (typeof value === "string" && /^\s*[{[]/.test(value)) {
      try {
        return expanded(JSON.parse(value));
      } catch {
        return value;
      }
    }
    if (Array.isArray(value)) return value.map(expanded);
    if (value && typeof value === "object") {
      return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, expanded(v)]));
    }
    return value;
  }
  function prettyXml(text) {
    const tokens = text.replace(/>\s+</g, "><").match(/<[^>]+>|[^<]+/g) ?? [];
    const lines = [];
    let depth = 0;
    let open = false;
    for (const token of tokens) {
      const tag = token.startsWith("<");
      const closing = token.startsWith("</");
      const single = token.startsWith("<?") || token.startsWith("<!") || token.endsWith("/>");
      if (!tag || closing && open) {
        lines[lines.length - 1] += token;
        if (closing) {
          depth -= 1;
          open = false;
        }
        continue;
      }
      if (closing) depth -= 1;
      lines.push("  ".repeat(Math.max(0, depth)) + token);
      open = !closing && !single;
      if (open) depth += 1;
    }
    return lines.join("\n");
  }
  function readable(body) {
    if (!body) return "";
    if (body.streamed) return `(${bytes(body.size)} streamed by, not kept)`;
    if (body.binary) return `(${bytes(body.size)} of binary data)`;
    let text = body.text || "";
    if (/^\s*</.test(text) && !body.truncated) {
      text = prettyXml(text);
    } else {
      try {
        text = JSON.stringify(JSON.parse(text), null, 2);
      } catch {
      }
    }
    return body.truncated ? `${text}
… (${body.size} bytes in all)` : text;
  }
  function sender(agent) {
    const known = [
      [/aws-cli\/(\d+\.\d+)/, "AWS CLI"],
      [/Boto3\/(\d+\.\d+)/i, "boto3"],
      [/aws-sdk-js\/(\d+\.\d+)/, "JavaScript SDK"],
      [/aws-sdk-java\/(\d+\.\d+)/, "Java SDK"],
      [/aws-sdk-go-v2\/(\d+\.\d+)/, "Go SDK"],
      [/aws-sdk-rust\/(\d+\.\d+)/, "Rust SDK"],
      [/Terraform\/(\d+\.\d+)/, "Terraform"],
      [/Mozilla/, "Browser"]
    ];
    for (const [pattern, name] of known) {
      const found = pattern.exec(agent);
      if (found) return found[1] ? `${name} ${found[1]}` : name;
    }
    return agent.split(" ")[0] ?? "";
  }

  // catalog.ts
  var CATEGORIES = [
    { name: "Storage", tile: "linear-gradient(135deg, #2e8b57, #7ac143)" },
    { name: "Application integration", tile: "linear-gradient(135deg, #b0084d, #ff4f8b)" },
    { name: "Databases", tile: "linear-gradient(135deg, #2e27ad, #527fff)" },
    { name: "Compute", tile: "linear-gradient(135deg, #c8511b, #ff9900)" },
    { name: "Management", tile: "linear-gradient(135deg, #116d5b, #3ba58f)" },
    { name: "Other services", tile: "linear-gradient(135deg, #545b64, #8d99a8)" },
    { name: "Security and identity", tile: "linear-gradient(135deg, #bd0816, #ff5252)" }
  ];
  var CATALOG = {
    s3: { category: "Storage", icon: "bucket", about: "Buckets and objects" },
    sqs: { category: "Application integration", icon: "queue", about: "Message queues" },
    sns: { title: "SNS", category: "Application integration", icon: "bell", about: "Topics and subscriptions", planned: "coming next" },
    rds: { title: "RDS", category: "Databases", icon: "database", about: "PostgreSQL, MySQL and MariaDB servers" },
    dynamodb: { title: "DynamoDB", category: "Databases", icon: "table", about: "Tables of items" },
    lambda: { title: "Lambda", category: "Compute", icon: "bolt", about: "Functions", planned: "planned" },
    cloudwatch: { title: "CloudWatch", category: "Management", icon: "chart", about: "Metrics, alarms and dashboards" },
    ssm: { title: "Systems Manager", category: "Management", icon: "sliders", about: "Parameter Store: settings by path" },
    secretsmanager: { title: "Secrets Manager", category: "Security and identity", icon: "lock", about: "Passwords and keys, with versions" },
    iam: { category: "Security and identity", icon: "key", about: "Roles, users and policies" },
    sts: { category: "Security and identity", icon: "badge", about: "Temporary credentials, used by tools" }
  };
  var PINNED = ["s3", "sqs", "dynamodb", "rds", "cloudwatch", "iam"];
  function look(name) {
    return CATALOG[name] || { category: "Other services", icon: "cube", about: "" };
  }
  function category(name) {
    return CATEGORIES.find((c) => c.name === look(name).category) ?? CATEGORIES[4];
  }
  var ICONS = {
    bucket: "M4 7c0-1.7 3.6-3 8-3s8 1.3 8 3-3.6 3-8 3-8-1.3-8-3zm0 0 1.6 11.2c.2 1.6 3 2.8 6.4 2.8s6.2-1.2 6.4-2.8L20 7",
    queue: "M3 7h12M3 12h12M3 17h8m6-10 4 5-4 5",
    bell: "M6 16V11a6 6 0 1 1 12 0v5l1.5 2h-15zM10 20a2 2 0 0 0 4 0",
    table: "M4 5h16v14H4zM4 10h16M4 15h16M10 5v14",
    database: "M5 6c0-1.7 3.1-3 7-3s7 1.3 7 3-3.1 3-7 3-7-1.3-7-3zm0 0v12c0 1.7 3.1 3 7 3s7-1.3 7-3V6M5 12c0 1.7 3.1 3 7 3s7-1.3 7-3",
    camera: "M4 8h3l2-3h6l2 3h3v11H4zm8 9a4 4 0 1 0 0-8 4 4 0 0 0 0 8z",
    stop: "M7 7h10v10H7z",
    play: "M8 5v14l11-7z",
    bolt: "M13 3 5 14h6l-1 7 8-11h-6z",
    key: "M8 16a4 4 0 1 1 3.9-5H21v3h-2v2h-3v-2h-4.1A4 4 0 0 1 8 16zm0-4h.01",
    badge: "M12 3 5 6v5c0 4.5 3 8.3 7 10 4-1.7 7-5.5 7-10V6zm-3 9 2 2 4-4",
    cube: "M12 3 4 7.5v9L12 21l8-4.5v-9zM4 7.5 12 12l8-4.5M12 12v9",
    chart: "M4 4v16h16M7 15l4-5 3 3 5-6",
    sliders: "M4 6h9m4 0h3M4 12h3m4 0h9M4 18h11m4 0h1M15 4v4M9 10v4M17 16v4",
    messages: "M5 4h14v16H5zM8 8h8M8 12h8M8 16h5",
    activity: "M3 12h4l3-7 4 14 3-7h4",
    folder: "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",
    file: "M7 3h7l5 5v13H7zM14 3v5h5",
    upload: "M12 16V4m0 0-5 5m5-5 5 5M5 20h14",
    download: "M12 4v12m0 0-5-5m5 5 5-5M5 20h14",
    copy: "M9 9h10v10H9zM5 15V5h10",
    grid: "M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z",
    search: "M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14zm5-2 4 4",
    cloud: "M7 18h10.5a4.5 4.5 0 0 0 .6-8.96A6 6 0 0 0 6.6 9.5 4.25 4.25 0 0 0 7 18Z",
    plus: "M12 5v14M5 12h14",
    refresh: "M20 11a8 8 0 1 0-2.3 5.7M20 4v7h-7",
    lock: "M6 11h12v9H6zM8 11V8a4 4 0 0 1 8 0v3",
    send: "M4 12 20 4l-6 16-3-7z",
    trash: "M5 7h14M10 7V4h4v3m-7 0 1 13h8l1-13"
  };
  function icon(name, size = 18) {
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.setAttribute("width", String(size));
    svg.setAttribute("height", String(size));
    svg.setAttribute("aria-hidden", "true");
    svg.setAttribute("class", "icon");
    const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
    path.setAttribute("d", ICONS[name] || ICONS.cube);
    svg.append(path);
    return svg;
  }
  function tileOf(glyph, gradient, size) {
    return h(
      "span",
      { class: "tile", style: `background:${gradient};width:${size}px;height:${size}px` },
      icon(glyph, Math.round(size * 0.56))
    );
  }
  function serviceTile(name, size = 40) {
    return tileOf(look(name).icon, category(name).tile, size);
  }
  function ordered(list2) {
    const rank = (name) => CATEGORIES.indexOf(category(name));
    return [...list2].sort((a, b) => rank(a.name) - rank(b.name));
  }
  function catalogue(services2) {
    const have = new Set(services2.map((s2) => s2.name));
    const planned = Object.entries(CATALOG).filter(([name, entry]) => entry.planned && !have.has(name)).map(([name, entry]) => ({ name, title: entry.title ?? name, planned: entry.planned }));
    const all = [...services2.map((s2) => ({ name: s2.name, title: s2.title, service: s2 })), ...planned];
    return CATEGORIES.map((c) => ({ category: c.name, services: all.filter((s2) => look(s2.name).category === c.name) })).filter(
      (g) => g.services.length
    );
  }

  // state.ts
  var API = "/_ferrocloud/";
  var state = {
    health: null,
    down: false,
    inventory: null,
    requests: [],
    /** The ID of the newest request seen. */
    last: 0,
    /** The text in the page's filter box. */
    filter: "",
    /** Per service, the listing shown. */
    tab: {}
  };
  async function get(path) {
    const response = await fetch(API + path, { cache: "no-store" });
    if (!response.ok) throw new Error(`${path}: ${response.status}`);
    return await response.json();
  }
  function services() {
    return state.inventory?.services ?? [];
  }
  function service(name) {
    return services().find((s2) => s2.name === name);
  }
  function matches(fields) {
    const needle = state.filter.trim().toLowerCase();
    return !needle || fields.some((f) => String(f).toLowerCase().includes(needle));
  }

  // frame.ts
  var BROWSERS = {};
  function renderStatus() {
    const health2 = state.health;
    if (state.down) {
      fill($("status"), h("span", { class: "pill down" }, h("i"), "Not answering"));
      return;
    }
    if (!health2) return;
    fill(
      $("status"),
      h("span", { class: "pill" }, h("i"), "Running"),
      h("span", { class: "pill" }, health2.region, h("small", null, "region")),
      h("span", { class: "pill" }, `Account ${health2.account.replace(/(\d{4})(?=\d)/g, "$1-")}`)
    );
  }
  function renderPins() {
    const have = new Set(services().map((s2) => s2.name));
    fill(
      $("pins"),
      PINNED.filter((name) => have.has(name)).map(
        (name) => h("a", { href: `#/s/${name}` }, serviceTile(name, 18), services().find((s2) => s2.name === name)?.title ?? name)
      ),
      h("span", { class: "sep" }),
      h("a", { href: "#/requests", class: "muted" }, icon("activity", 15), "Requests")
    );
  }
  function servicesMenu() {
    return h(
      "div",
      { class: "menu-panel" },
      catalogue(services()).map(
        ({ category: category2, services: list2 }) => h(
          "section",
          null,
          h("h3", null, category2),
          list2.map(
            (s2) => h(
              "a",
              { href: s2.planned ? null : `#/s/${s2.name}`, class: s2.planned ? "soon" : null },
              serviceTile(s2.name, 28),
              h("span", null, h("b", null, s2.title), h("small", null, s2.planned ? `${look(s2.name).about} · ${s2.planned}` : look(s2.name).about))
            )
          )
        )
      )
    );
  }
  function toggleMenu(force) {
    const holder = $("menu");
    const open = force ?? holder.hidden;
    holder.hidden = !open;
    if (open) fill(holder, servicesMenu());
  }
  function searchResults(text) {
    const needle = text.trim().toLowerCase();
    if (!needle) return [];
    const found = [];
    for (const s2 of ordered(services())) {
      if (`${s2.title} ${s2.name} ${look(s2.name).about}`.toLowerCase().includes(needle)) {
        found.push(result(`#/s/${s2.name}`, serviceTile(s2.name, 24), s2.title, look(s2.name).about));
      }
      for (const listing of s2.listings) {
        for (const item of listing.items) {
          if (!(item.cells[0] ?? "").toLowerCase().includes(needle)) continue;
          const browser = BROWSERS[s2.name];
          const href = browser?.page ? `#/s/${s2.name}/${encodeURIComponent(item.cells[0])}/` : `#/s/${s2.name}`;
          found.push(result(href, serviceTile(s2.name, 24), item.cells[0], `${s2.title} · ${listing.title}`));
        }
      }
    }
    return found.slice(0, 12);
  }
  function result(href, tile, title, note) {
    return h(
      "a",
      { href, onclick: () => closeSearch() },
      tile,
      h("span", null, h("b", null, title), h("small", null, note))
    );
  }
  function closeSearch() {
    $("results").hidden = true;
    $("search").value = "";
  }
  function setUpTopBar() {
    $("services").addEventListener("click", (e) => {
      e.stopPropagation();
      toggleMenu();
    });
    const search = $("search");
    const results = $("results");
    search.addEventListener("input", () => {
      const found = searchResults(search.value);
      results.hidden = !search.value.trim();
      fill(results, found.length ? found : h("p", { class: "muted" }, "Nothing here by that name."));
    });
    search.addEventListener("keydown", (e) => {
      if (e.key === "Enter") results.querySelector("a")?.click();
    });
    addEventListener("click", (e) => {
      if (!e.target.closest("#menu")) toggleMenu(false);
      if (!e.target.closest(".search")) $("results").hidden = true;
    });
    addEventListener("keydown", (e) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        search.focus();
      }
      if (e.key === "Escape") {
        closeDrawer();
        toggleMenu(false);
        closeSearch();
      }
    });
  }
  function renderSide(route2) {
    const side = $("side");
    const s2 = route2.page === "service" ? services().find((x) => x.name === route2.name) : void 0;
    document.body.classList.toggle("with-side", Boolean(s2));
    if (!s2) {
      side.replaceChildren();
      return;
    }
    const nav = BROWSERS[s2.name]?.nav;
    if (nav) {
      const at = route2.path.split("/")[0];
      fill(
        side,
        h("a", { class: "side-title", href: `#/s/${s2.name}` }, serviceTile(s2.name, 28), h("span", null, s2.title)),
        nav.map((n) => {
          const count = n.listing ? s2.listings.find((l) => l.title === n.listing)?.items.length : void 0;
          return h("a", { href: `#/s/${s2.name}${n.path ? `/${n.path}` : ""}`, class: n.path === at ? "on" : null }, n.label, count != null ? h("span", { class: "count" }, count) : null);
        }),
        h("hr"),
        h("a", { href: "#/requests", onclick: () => state.filter = s2.name }, "Requests to ", s2.title)
      );
      return;
    }
    const chosen = state.tab[s2.name] ?? 0;
    fill(
      side,
      h("a", { class: "side-title", href: `#/s/${s2.name}` }, serviceTile(s2.name, 28), h("span", null, s2.title)),
      s2.listings.map(
        (l, i) => h(
          "a",
          {
            href: `#/s/${s2.name}`,
            class: i === chosen && !route2.path ? "on" : null,
            onclick: () => {
              state.tab[s2.name] = i;
            }
          },
          l.title,
          h("span", { class: "count" }, l.items.length)
        )
      ),
      h("hr"),
      h("a", { href: "#/requests", onclick: () => state.filter = s2.name }, "Requests to ", s2.title)
    );
  }
  function openDrawer(title, ...content) {
    const drawer = $("drawer");
    fill(
      drawer,
      h("header", null, h("h2", null, title), h("button", { class: "close", title: "Close", onclick: closeDrawer }, "×")),
      ...content
    );
    drawer.hidden = false;
  }
  function closeDrawer() {
    $("drawer").hidden = true;
    document.querySelectorAll("tbody tr.on").forEach((row) => row.classList.remove("on"));
  }
  function crumbs(...parts) {
    const links = [h("a", { href: "#/" }, "Console Home")];
    for (const [label, href] of parts) {
      links.push(h("span", { class: "sep" }, "›"), href ? h("a", { href }, label) : h("span", null, label));
    }
    return h("nav", { class: "crumbs" }, links);
  }
  function heading(title, about, ...actions) {
    return h(
      "header",
      { class: "page-head" },
      h("div", null, h("h1", null, title), about ? h("p", null, about) : null),
      h("div", { class: "actions" }, actions)
    );
  }
  function container(title, options, ...body) {
    return h(
      "section",
      { class: "container" },
      h(
        "header",
        null,
        h("h2", null, title, options.count != null ? h("span", { class: "count" }, ` (${options.count})`) : null),
        options.info ? h("span", { class: "info" }, options.info) : null,
        h("div", { class: "actions" }, options.actions ?? [])
      ),
      body
    );
  }
  function button(label, onclick, kind = "") {
    return h("button", { class: `button ${kind}`, onclick }, label);
  }
  function iconButton(glyph, label, onclick, kind = "") {
    return button([icon(glyph, 16), label], onclick, kind);
  }
  function actionsMenu(label, choices, kind = "") {
    const menu = h("div", { class: "dropdown", hidden: true, role: "menu" });
    const close = () => {
      menu.hidden = true;
      removeEventListener("click", close);
    };
    const toggle = button([label, h("span", { class: "caret" }, "▾")], (e) => {
      e.stopPropagation();
      if (!menu.hidden) return close();
      fill(
        menu,
        choices().map((c) => [
          c.line ? h("hr") : null,
          h("button", { class: c.danger ? "danger" : null, disabled: c.disabled, role: "menuitem", onclick: () => (close(), c.run()) }, c.label)
        ])
      );
      menu.hidden = false;
      addEventListener("click", close);
    }, kind);
    return h("span", { class: "dropdown-holder" }, toggle, menu);
  }
  function notice(text, kind = "ok") {
    const note = h(
      "div",
      { class: `notice ${kind}` },
      h("span", null, text),
      h("button", { class: "close", onclick: () => note.remove() }, "×")
    );
    $("notices").append(note);
    setTimeout(() => note.remove(), 6e3);
  }
  function filterBox(onChange, placeholder = "Find by name") {
    return h("input", {
      class: "filter",
      type: "search",
      placeholder,
      value: state.filter,
      oninput: (e) => {
        state.filter = e.target.value;
        onChange();
      }
    });
  }
  function table(columns, rows, empty2, options = {}) {
    const body = h("tbody");
    const wrap = h("div", { class: "table" });
    let opened = null;
    const chosen = /* @__PURE__ */ new Set();
    let keys = [];
    const all = h("input", { type: "checkbox", "aria-label": "Choose all" });
    const changed = () => {
      all.checked = keys.length > 0 && keys.every((k) => chosen.has(k));
      all.indeterminate = !all.checked && keys.some((k) => chosen.has(k));
      options.onSelect?.([...chosen]);
    };
    all.addEventListener("change", () => {
      for (const k of keys) {
        if (all.checked) chosen.add(k);
        else chosen.delete(k);
      }
      body.querySelectorAll("td.pick input").forEach((box) => box.checked = all.checked);
      body.querySelectorAll("tr").forEach((tr) => tr.classList.toggle("chosen", all.checked));
      changed();
    });
    const update2 = () => {
      const shown2 = rows();
      keys = shown2.map((r) => r.key);
      if (!options.keep) {
        for (const k of [...chosen]) if (!keys.includes(k)) chosen.delete(k);
      }
      if (!shown2.length) {
        fill(wrap, empty2());
        changed();
        return;
      }
      fill(
        body,
        shown2.map((row) => {
          const box = h("input", { type: "checkbox", checked: chosen.has(row.key), "aria-label": "Choose" });
          const pick = options.select ? h("td", { class: "pick", onclick: (e) => e.stopPropagation() }, box) : null;
          box.addEventListener("change", () => {
            if (box.checked) chosen.add(row.key);
            else chosen.delete(row.key);
            box.closest("tr")?.classList.toggle("chosen", box.checked);
            changed();
          });
          const tr = h(
            "tr",
            {
              class: [!$("drawer").hidden && row.key === opened ? "on" : "", chosen.has(row.key) ? "chosen" : ""].join(" ").trim() || null,
              "data-key": String(row.key),
              onclick: () => {
                body.querySelectorAll("tr.on").forEach((r) => r.classList.remove("on"));
                tr.classList.add("on");
                opened = row.key;
                row.open();
              }
            },
            pick,
            row.cells.map(
              (cell2, i) => h("td", { class: row.mono?.includes(i) ? "mono" : null, title: typeof cell2 === "string" ? cell2 : null }, cell2)
            )
          );
          return tr;
        })
      );
      const head = h("tr", null, options.select ? h("th", { class: "pick" }, all) : null, (typeof columns === "function" ? columns() : columns).map((c) => h("th", null, c)));
      const thead = wrap.querySelector("thead");
      if (!wrap.contains(body)) {
        fill(wrap, h("table", null, h("thead", null, head), body));
      } else if (thead && thead.textContent !== head.textContent) {
        thead.replaceChildren(head);
      }
      changed();
    };
    update2();
    return { el: wrap, update: update2, selected: () => [...chosen] };
  }
  function empty(title, line2, command) {
    return h("div", { class: "empty" }, h("strong", null, title), line2 ? h("p", null, line2) : null, command ? h("code", null, command) : null);
  }
  function filtered(items2) {
    return items2.filter((item) => matches(item.cells));
  }

  // aws.ts
  async function call(target, operation2, input) {
    const response = await fetch("/", {
      method: "POST",
      headers: { "x-amz-target": `${target}.${operation2}`, "content-type": "application/x-amz-json-1.0" },
      body: JSON.stringify(input)
    });
    const answer = await response.json().catch(() => ({}));
    if (!response.ok) throw new Error(String(answer.message ?? answer.Message ?? `${operation2}: ${response.status}`));
    return answer;
  }
  var dynamodb = (operation2, input) => call("DynamoDB_20120810", operation2, input);
  async function query(service2, version, action, params = {}) {
    const form = new URLSearchParams({ Action: action, Version: version });
    for (const [key, value] of Object.entries(params)) if (value !== void 0 && value !== "") form.set(key, String(value));
    const region = state.health?.region ?? "us-east-1";
    const response = await fetch("/", {
      method: "POST",
      headers: {
        "content-type": "application/x-www-form-urlencoded; charset=utf-8",
        authorization: `AWS4-HMAC-SHA256 Credential=console/20200101/${region}/${service2}/aws4_request, SignedHeaders=host, Signature=console`
      },
      body: form
    });
    const doc = new DOMParser().parseFromString(await response.text(), "application/xml");
    if (!response.ok) throw new Error(doc.getElementsByTagName("Message")[0]?.textContent ?? `${action}: ${response.status}`);
    return doc.getElementsByTagName(`${action}Result`)[0] ?? doc.documentElement;
  }
  function child(el, name) {
    return el ? [...el.children].find((c) => c.localName === name) : void 0;
  }
  function field(el, name) {
    return child(el, name)?.textContent ?? "";
  }
  function items(el, list2) {
    return [...child(el, list2)?.children ?? []];
  }
  var rds = (action, params = {}) => query("rds", "2014-10-31", action, params);
  var cloudwatch = (operation2, input) => call("GraniteServiceVersion20100801", operation2, input);

  // form.ts
  function field2(label, control, options = {}) {
    const error = h("div", { class: "field-error", hidden: true });
    const el = h(
      "div",
      { class: "field" },
      h("label", null, label, options.optional ? h("span", { class: "optional" }, " - optional") : null),
      options.hint ? h("div", { class: "field-hint" }, options.hint) : null,
      control,
      error,
      options.constraint ? h("div", { class: "field-constraint" }, options.constraint) : null
    );
    return {
      el,
      error(message) {
        error.hidden = !message;
        error.textContent = message ? `⚠ ${message}` : "";
        control.classList.toggle("invalid", Boolean(message));
      }
    };
  }
  function textInput(options = {}) {
    return h("input", {
      class: `input${options.mono ? " mono" : ""}`,
      type: "text",
      value: options.value ?? "",
      placeholder: options.placeholder ?? "",
      autocomplete: "off",
      spellcheck: "false"
    });
  }
  function radioTiles(name, choices, chosen) {
    let current2 = chosen;
    const listeners = [];
    const tiles = choices.map((choice) => {
      const input = h("input", { type: "radio", name, value: choice.value, checked: choice.value === chosen });
      const tile = h("label", { class: `tile-choice${choice.value === chosen ? " on" : ""}` }, input, h("span", null, h("b", null, choice.title), h("small", null, choice.about)));
      input.addEventListener("change", () => {
        current2 = choice.value;
        tiles.forEach((t) => t.classList.toggle("on", t === tile));
        listeners.forEach((listen) => listen(current2));
      });
      return tile;
    });
    return {
      el: h("div", { class: "tiles" }, tiles),
      value: () => current2,
      onChange: (listener) => listeners.push(listener)
    };
  }

  // dialog.ts
  function dialog(options) {
    const problem = h("div", { class: "alert bad", hidden: true });
    const main = h("button", { class: `button ${options.danger ? "danger" : "primary"}` }, options.action);
    const backdrop = h(
      "div",
      { class: "backdrop", role: "presentation" },
      h(
        "div",
        { class: "dialog", role: "dialog", "aria-modal": "true", "aria-label": options.title },
        h("header", null, h("h2", null, options.title), h("button", { class: "close", title: "Close", onclick: () => close() }, "×")),
        h("div", { class: "dialog-body" }, problem, options.body),
        h("footer", null, h("button", { class: "button link", onclick: () => close() }, "Cancel"), main)
      )
    );
    const before = document.activeElement;
    const close = () => {
      backdrop.remove();
      removeEventListener("keydown", keys, true);
      before?.focus();
    };
    const focusable = () => [...backdrop.querySelectorAll("input, button:not([disabled]), select, textarea")];
    const keys = (e) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        close();
      }
      if (e.key === "Enter" && !(e.target instanceof HTMLTextAreaElement) && !main.disabled) {
        e.preventDefault();
        main.click();
      }
      if (e.key === "Tab") {
        const all = focusable();
        const at = all.indexOf(document.activeElement);
        const next = e.shiftKey ? at <= 0 ? all.length - 1 : at - 1 : (at + 1) % all.length;
        e.preventDefault();
        all[next]?.focus();
      }
    };
    main.addEventListener("click", async () => {
      main.disabled = true;
      problem.hidden = true;
      try {
        await options.confirm();
        close();
      } catch (e) {
        problem.textContent = e.message;
        problem.hidden = false;
        main.disabled = false;
      }
    });
    backdrop.addEventListener("mousedown", (e) => {
      if (e.target === backdrop) close();
    });
    addEventListener("keydown", keys, true);
    document.body.append(backdrop);
    (focusable().find((el) => el.tagName === "INPUT") ?? main).focus();
    return {
      enable(on) {
        main.disabled = !on;
      }
    };
  }
  function confirmDanger(options) {
    const body = [h("div", { class: "alert warn" }, h("span", null, options.warning))];
    let typed2 = null;
    if (options.typeName) {
      typed2 = textInput({ placeholder: options.typeName, mono: true });
      body.push(field2(`To confirm, type "${options.typeName}" in the field.`, typed2).el);
    }
    const open = dialog({ title: options.title, body, action: options.action, danger: true, confirm: options.run });
    if (typed2) {
      const input = typed2;
      open.enable(false);
      input.addEventListener("input", () => open.enable(input.value === options.typeName));
    }
  }

  // graphs.ts
  var RANGES = [
    ["1h", 3600, 60],
    ["3h", 3 * 3600, 60],
    ["12h", 12 * 3600, 300],
    ["1d", 86400, 300],
    ["1w", 7 * 86400, 3600]
  ];
  var COLORS = ["#688ae8", "#2ea597", "#c33d69", "#e07941", "#8456ce", "#3184c2", "#b2911c", "#962249"];
  function dimensionList(d) {
    return Object.entries(d).map(([Name, Value]) => ({ Name, Value }));
  }
  function dimensionsOf(list2) {
    return Object.fromEntries((list2 ?? []).map((d) => [d.Name, d.Value]));
  }
  function dimensionText(d) {
    return Object.entries(d).map(([k, v]) => `${k}=${v}`).join(", ");
  }
  function clock(seconds, long) {
    const at = new Date(seconds * 1e3);
    const time2 = at.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
    return long ? `${at.toLocaleDateString([], { month: "short", day: "numeric" })} ${time2}` : time2;
  }
  function top(max) {
    if (max <= 0) return 3;
    const step = 10 ** Math.floor(Math.log10(max / 3));
    for (const m of [1, 2, 2.5, 5, 10]) if (step * m * 3 >= max) return step * m * 3;
    return max;
  }
  function number(v) {
    return Math.abs(v) >= 100 || Number.isInteger(v) ? Math.round(v).toLocaleString() : v.toFixed(2);
  }
  function short(v) {
    for (const [size, unit] of [[1e12, "T"], [1e9, "G"], [1e6, "M"], [1e3, "k"]]) {
      if (Math.abs(v) >= size) return `${+(v / size).toFixed(1)}${unit}`;
    }
    return number(v);
  }
  var SVG = "http://www.w3.org/2000/svg";
  function s(tag, attributes) {
    const el = document.createElementNS(SVG, tag);
    for (const [k, v] of Object.entries(attributes)) el.setAttribute(k, String(v));
    return el;
  }
  function chart(times, lines, long, options = {}) {
    const [w, ht, left, bottom, upper] = [options.width ?? 360, options.height ?? 150, 34, 18, 8];
    const values = lines.flatMap((l) => l.values.filter((v) => v != null));
    if (options.threshold != null) values.push(options.threshold);
    const max = top(Math.max(0, ...values));
    const x = (i) => left + (times.length > 1 ? i * (w - left - 4) / (times.length - 1) : 0);
    const y = (v) => upper + (1 - v / max) * (ht - bottom - upper);
    const svg = s("svg", { viewBox: `0 0 ${w} ${ht}`, class: "graph-svg", role: "img" });
    if (options.height) svg.style.height = `${options.height}px`;
    for (let i = 0; i < 4; i++) {
      const v = max - i * max / 3;
      svg.append(s("line", { x1: left, x2: w, y1: y(v), y2: y(v), class: "rule" }));
      const label = s("text", { x: left - 6, y: y(v) + 3, "text-anchor": "end", class: "tick" });
      label.textContent = short(v);
      svg.append(label);
    }
    for (let i = 0; i < 5 && times.length > 1; i++) {
      const at = Math.round(i * (times.length - 1) / 4);
      const label = s("text", { x: x(at), y: ht - 4, "text-anchor": ["start", "middle", "middle", "middle", "end"][i], class: "tick" });
      label.textContent = clock(times[at], long);
      svg.append(label);
    }
    for (const line2 of lines) {
      let d = "";
      line2.values.forEach((v, i) => {
        if (v == null) return;
        d += `${d && line2.values[i - 1] != null ? "L" : "M"}${x(i).toFixed(1)},${y(v).toFixed(1)}`;
      });
      if (d) svg.append(s("path", { d, stroke: line2.color, class: "series" }));
    }
    if (options.threshold != null) {
      svg.append(s("line", { x1: left, x2: w, y1: y(options.threshold), y2: y(options.threshold), class: "threshold" }));
    }
    const cursor = s("line", { y1: upper, y2: ht - bottom, class: "cursor", visibility: "hidden" });
    svg.append(cursor);
    const tip = h("div", { class: "graph-tip", hidden: true });
    const holder = h("div", { class: "graph-plot" }, svg, tip);
    svg.addEventListener("mousemove", (e) => {
      if (!times.length) return;
      const box = svg.getBoundingClientRect();
      const at = (e.clientX - box.left) / box.width * w;
      const i = Math.max(0, Math.min(times.length - 1, Math.round((at - left) / (w - left - 4) * (times.length - 1))));
      cursor.setAttribute("x1", String(x(i)));
      cursor.setAttribute("x2", String(x(i)));
      cursor.setAttribute("visibility", "visible");
      tip.hidden = false;
      tip.replaceChildren(
        h("b", null, clock(times[i], true)),
        ...lines.map((l) => h("span", null, h("i", { style: `background:${l.color}` }), `${l.label}: `, l.values[i] == null ? "no data" : number(l.values[i])))
      );
      const right = x(i) / w * box.width > box.width / 2;
      tip.style.left = right ? "" : `${x(i) / w * 100 + 2}%`;
      tip.style.right = right ? `${100 - x(i) / w * 100 + 2}%` : "";
    });
    svg.addEventListener("mouseleave", () => {
      cursor.setAttribute("visibility", "hidden");
      tip.hidden = true;
    });
    return holder;
  }
  function sparkline(values, color) {
    const [w, ht] = [120, 28];
    const max = Math.max(1e-9, ...values.filter((v) => v != null));
    let d = "";
    values.forEach((v, i) => {
      if (v == null) return;
      const px = values.length > 1 ? i * w / (values.length - 1) : 0;
      d += `${d && values[i - 1] != null ? "L" : "M"}${px.toFixed(1)},${(ht - 2 - v / max * (ht - 4)).toFixed(1)}`;
    });
    const svg = s("svg", { viewBox: `0 0 ${w} ${ht}`, class: "spark" });
    if (d) svg.append(s("path", { d, stroke: color, class: "series" }));
    return svg;
  }
  function graphCard(title, about, times, drawn, long, options = {}) {
    return h(
      "div",
      { class: "graph" },
      h("h3", null, title),
      h("div", { class: "graph-about" }, about),
      drawn.length ? chart(times, drawn, long, options) : h("div", { class: "graph-empty" }, "No data yet"),
      h("div", { class: "graph-legend" }, drawn.map((l) => h("span", null, h("i", { style: `background:${l.color}` }), l.label)))
    );
  }
  async function splitLines(graph) {
    const split = graph.split;
    if (!split) return graph.lines ?? [];
    const found = await cloudwatch("ListMetrics", {
      Namespace: split.namespace,
      MetricName: split.metric,
      Dimensions: dimensionList(split.dimensions)
    });
    const values = /* @__PURE__ */ new Set();
    for (const m of found.Metrics ?? []) {
      const dims = m.Dimensions ?? [];
      if (dims.length !== Object.keys(split.dimensions).length + 1) continue;
      const value = dims.find((d) => d.Name === split.by)?.Value;
      if (value) values.add(value);
    }
    return [...values].sort().slice(0, COLORS.length).map((value) => ({
      label: value,
      namespace: split.namespace,
      metric: split.metric,
      dimensions: { ...split.dimensions, [split.by]: value },
      stat: split.stat
    }));
  }
  function periods(span, period) {
    const end = Math.ceil(Date.now() / 1e3 / period) * period;
    const start4 = end - span;
    const times = [];
    for (let t = start4; t < end; t += period) times.push(t);
    return { start: start4, end, times };
  }
  async function readLines(lines, span, period) {
    const { start: start4, end, times } = periods(span, period);
    const results = lines.map(() => /* @__PURE__ */ new Map());
    for (let from = 0; from < lines.length; from += 500) {
      const chunk = lines.slice(from, from + 500);
      const answer = await cloudwatch("GetMetricData", {
        MetricDataQueries: chunk.map((line2, i) => ({
          Id: `m${from + i}`,
          MetricStat: {
            Metric: { Namespace: line2.namespace, MetricName: line2.metric, Dimensions: dimensionList(line2.dimensions) },
            Period: period,
            Stat: line2.stat
          }
        })),
        StartTime: start4,
        EndTime: end,
        ScanBy: "TimestampAscending"
      });
      for (const r of answer.MetricDataResults ?? []) {
        const points = results[Number(String(r.Id).slice(1))];
        (r.Timestamps ?? []).forEach((t, i) => points?.set(Math.round(t), r.Values[i]));
      }
    }
    const values = lines.map((line2, i) => {
      const none = line2.stat === "Sum" || line2.stat === "SampleCount" ? 0 : null;
      return times.map((t) => results[i].get(t) ?? none);
    });
    return { times, values };
  }
  async function read(graphs, span, period) {
    const all = await Promise.all(graphs.map(splitLines));
    const { times, values } = await readLines(all.flat(), span, period);
    let next = 0;
    const drawn = all.map((lines) => lines.map((line2, l) => ({ label: line2.label, color: COLORS[l % COLORS.length], values: values[next++] })));
    return { times, drawn };
  }
  function rangePicker(onChange, start4 = 1) {
    let range = start4;
    const choices = RANGES.map(
      ([label], i) => h(
        "button",
        {
          class: i === range ? "on" : null,
          type: "button",
          onclick: () => {
            range = i;
            choices.forEach((c, j) => c.classList.toggle("on", j === i));
            onChange();
          }
        },
        label
      )
    );
    return { el: h("div", { class: "segmented", role: "group", "aria-label": "Time range" }, choices), chosen: () => RANGES[range] };
  }
  async function listMetrics(input) {
    const out = [];
    let token;
    do {
      const answer = await cloudwatch("ListMetrics", { ...input, ...token ? { NextToken: token } : {} });
      out.push(...answer.Metrics ?? []);
      token = answer.NextToken;
    } while (token);
    return out;
  }

  // alarms.ts
  var OPERATORS = {
    GreaterThanThreshold: ">",
    GreaterThanOrEqualToThreshold: "≥",
    LessThanThreshold: "<",
    LessThanOrEqualToThreshold: "≤"
  };
  function stateLabel(state2) {
    const [kind, text] = state2 === "ALARM" ? ["bad", "In alarm"] : state2 === "OK" ? ["ok", "OK"] : ["info", "Insufficient data"];
    return h("span", { class: `status ${kind}` }, text);
  }
  function condition(a) {
    const minutes = Number(a.Period) / 60;
    const unit = minutes === 1 ? "minute" : `${minutes}-minute periods`;
    const of = a.DatapointsToAlarm && a.DatapointsToAlarm !== a.EvaluationPeriods ? `${a.DatapointsToAlarm} of ${a.EvaluationPeriods}` : `${a.EvaluationPeriods}`;
    return `${a.Statistic ?? a.ExtendedStatistic ?? ""} ${OPERATORS[String(a.ComparisonOperator)] ?? a.ComparisonOperator} ${a.Threshold} for ${of} ${unit}`;
  }
  function watched(a) {
    return {
      label: String(a.MetricName),
      namespace: String(a.Namespace),
      metric: String(a.MetricName),
      dimensions: dimensionsOf(a.Dimensions),
      stat: String(a.Statistic ?? a.ExtendedStatistic ?? "Average")
    };
  }
  function select(options, chosen = options[0]?.[0]) {
    return h("select", { class: "input" }, options.map(([value, label]) => h("option", { value, selected: value === chosen }, label)));
  }
  function createAlarm(target, done, existing) {
    const metric = select(target.metrics.map((m, i) => [String(i), `${m.label} (${m.stat})`]));
    const operator = select(Object.entries(OPERATORS), existing ? String(existing.ComparisonOperator) : void 0);
    const threshold = textInput({ value: existing ? String(existing.Threshold) : "1" });
    const minutes = textInput({ value: existing ? String(existing.EvaluationPeriods) : "1" });
    const slug = (label) => label.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
    const name = textInput({ value: existing ? String(existing.AlarmName) : `${target.prefix}-${slug(target.metrics[0]?.label ?? "alarm")}`, mono: true });
    if (existing) name.readOnly = true;
    metric.addEventListener("change", () => {
      name.value = `${target.prefix}-${slug(target.metrics[Number(metric.value)].label)}`;
    });
    const period = existing ? Number(existing.Period) : 60;
    const thresholdField = field2("Threshold", h("div", { class: "inline" }, operator, threshold));
    const minutesField = field2("For", h("div", { class: "inline" }, minutes, h("span", { class: "muted" }, period === 60 ? "minutes in a row" : `periods of ${period / 60} minutes in a row`)));
    const open = dialog({
      title: existing ? `Edit alarm ${existing.AlarmName}` : "Create alarm",
      body: [
        field2("Metric", metric).el,
        thresholdField.el,
        minutesField.el,
        field2("Alarm name", name, { constraint: "Unique in the account. Its actions are kept; with no SNS here yet, nothing is sent." }).el
      ],
      action: existing ? "Save" : "Create alarm",
      confirm: async () => {
        const line2 = target.metrics[Number(metric.value)];
        const percentile = /^p\d/.test(line2.stat);
        await cloudwatch("PutMetricAlarm", {
          ...existing ? {
            AlarmDescription: existing.AlarmDescription,
            DatapointsToAlarm: existing.DatapointsToAlarm,
            TreatMissingData: existing.TreatMissingData,
            AlarmActions: existing.AlarmActions,
            OKActions: existing.OKActions,
            InsufficientDataActions: existing.InsufficientDataActions
          } : { TreatMissingData: "notBreaching" },
          AlarmName: name.value.trim(),
          Namespace: line2.namespace,
          MetricName: line2.metric,
          Dimensions: dimensionList(line2.dimensions),
          ...percentile ? { ExtendedStatistic: line2.stat } : { Statistic: line2.stat },
          Period: period,
          EvaluationPeriods: Number(minutes.value),
          Threshold: Number(threshold.value),
          ComparisonOperator: operator.value
        });
        notice(existing ? `Saved alarm ${name.value.trim()}` : `Created alarm ${name.value.trim()}`);
        done();
      }
    });
    const check = () => {
      const t = threshold.value.trim() !== "" && Number.isFinite(Number(threshold.value));
      const m = /^\d+$/.test(minutes.value.trim()) && Number(minutes.value) >= 1;
      thresholdField.error(t ? null : "A number.");
      minutesField.error(m ? null : "A whole number, 1 or more.");
      open.enable(t && m && name.value.trim() !== "");
    };
    [threshold, minutes, name].forEach((input) => input.addEventListener("input", check));
  }
  function setState(a, done) {
    const state2 = select([
      ["ALARM", "In alarm"],
      ["OK", "OK"],
      ["INSUFFICIENT_DATA", "Insufficient data"]
    ]);
    const reason = textInput({ value: "Set from the console" });
    dialog({
      title: `Set the state of ${a.AlarmName}`,
      body: [field2("State", state2, { hint: "Kept until the alarm is next worked out against its data, as SetAlarmState does." }).el, field2("Reason", reason).el],
      action: "Set state",
      confirm: async () => {
        await cloudwatch("SetAlarmState", { AlarmName: a.AlarmName, StateValue: state2.value, StateReason: reason.value || "Set from the console" });
        notice(`${a.AlarmName} is now ${state2.selectedOptions[0].textContent}`);
        done();
      }
    });
  }
  var FILTERS = [
    ["", "All"],
    ["ALARM", "In alarm"],
    ["OK", "OK"],
    ["INSUFFICIENT_DATA", "Insufficient data"]
  ];
  function alarmsPage(main, opened) {
    let alarms = [];
    let shown2 = "";
    let chosen = opened;
    const filters = FILTERS.map(
      ([value, label]) => h(
        "button",
        {
          type: "button",
          class: value === shown2 ? "on" : null,
          onclick: () => {
            shown2 = value;
            filters.forEach((b, i) => b.classList.toggle("on", FILTERS[i][0] === value));
            list2.update();
          }
        },
        label
      )
    );
    const remove2 = iconButton("trash", "Delete", () => {
      const names = list2.selected().map(String);
      confirmDanger({
        title: names.length === 1 ? `Delete alarm ${names[0]}?` : `Delete ${names.length} alarms?`,
        warning: "The alarms and their history are deleted.",
        typeName: names.length > 1 ? "delete" : void 0,
        action: "Delete",
        run: async () => {
          await cloudwatch("DeleteAlarms", { AlarmNames: names });
          notice(names.length === 1 ? `Deleted alarm ${names[0]}` : `Deleted ${names.length} alarms`);
          if (names.includes(chosen)) chosen = "";
          await load();
        }
      });
    });
    remove2.disabled = true;
    const list2 = table(
      ["Name", "State", "Metric", "Condition", "Last change"],
      () => alarms.filter((a) => !shown2 || a.StateValue === shown2).map((a) => ({
        key: String(a.AlarmName),
        cells: [
          String(a.AlarmName),
          stateLabel(String(a.StateValue)),
          `${a.Namespace} · ${a.MetricName}${a.Dimensions?.length ? ` · ${dimensionText(dimensionsOf(a.Dimensions))}` : ""}`,
          condition(a),
          new Date(Number(a.StateUpdatedTimestamp) * 1e3).toLocaleString()
        ],
        mono: [2],
        open: () => {
          chosen = String(a.AlarmName);
          history.replaceState(null, "", `#/s/cloudwatch/alarms/${encodeURIComponent(chosen)}`);
          void detail();
        }
      })),
      () => alarms.length ? empty("No alarms in this state") : empty("No alarms yet", "An alarm watches a metric and changes state when it crosses a threshold. Choose a metric to watch on the Metrics page, or:", "aws cloudwatch put-metric-alarm --alarm-name … --namespace … --metric-name …"),
      {
        select: true,
        onSelect: (keys) => {
          remove2.disabled = !keys.length;
        }
      }
    );
    const count = h("span", { class: "count" }, " (0)");
    const below = h("div");
    async function detail() {
      const a = alarms.find((x) => x.AlarmName === chosen);
      if (!a) {
        below.replaceChildren();
        return;
      }
      const period = Number(a.Period) || 60;
      const span = Math.max(30, Number(a.EvaluationPeriods) * 3) * period;
      const [data, past] = await Promise.all([
        readLines([watched(a)], span, period).catch(() => null),
        cloudwatch("DescribeAlarmHistory", { AlarmName: chosen, MaxRecords: 20 }).catch(() => ({}))
      ]);
      if (chosen !== a.AlarmName) return;
      const graph = data ? graphCard(
        `${a.MetricName}${a.Dimensions?.length ? ` · ${a.Dimensions.map((d) => d.Value).join(", ")}` : ""}`,
        `${a.Statistic ?? a.ExtendedStatistic} per ${period === 60 ? "minute" : `${period / 60} minutes`}, and the threshold (red)`,
        data.times,
        [{ label: String(a.MetricName), color: "#c33d69", values: data.values[0] }],
        span > 86400,
        { threshold: Number(a.Threshold), width: 560 }
      ) : empty("Couldn't read the metric");
      const items2 = past.AlarmHistoryItems ?? [];
      below.replaceChildren(
        container(
          chosen,
          {
            actions: [
              button("Set state…", () => setState(a, () => void load())),
              button("Edit", () => createAlarm({ prefix: "", metrics: [watched(a)] }, () => void load(), a))
            ]
          },
          h(
            "div",
            { class: "body alarm-detail" },
            h("div", null, stateLabel(String(a.StateValue)), h("p", { class: "muted" }, String(a.StateReason ?? "")), graph),
            h(
              "div",
              null,
              h("h3", { class: "sub" }, "History"),
              items2.length ? h(
                "table",
                { class: "attributes" },
                h(
                  "tbody",
                  null,
                  items2.map(
                    (i) => h("tr", null, h("td", { class: "mono" }, new Date(Number(i.Timestamp) * 1e3).toLocaleTimeString()), h("td", null, i.HistoryItemType), h("td", null, i.HistorySummary))
                  )
                )
              ) : h("p", { class: "muted" }, "Nothing yet.")
            )
          )
        )
      );
    }
    async function load() {
      try {
        const answer = await cloudwatch("DescribeAlarms", { MaxRecords: 100 });
        alarms = answer.MetricAlarms ?? [];
      } catch (e) {
        notice(e.message, "bad");
      }
      count.textContent = ` (${alarms.length})`;
      list2.update();
      await detail();
    }
    const panel = container(
      "Alarms",
      {
        actions: [
          h("div", { class: "segmented", role: "group", "aria-label": "State" }, filters),
          remove2,
          iconButton("plus", "Create alarm", () => {
            location.hash = "#/s/cloudwatch/metrics";
            notice("Choose the metric to watch, then Create alarm");
          }, "primary")
        ]
      },
      h("p", { class: "muted graph-note" }, "Worked out every 10 seconds against the data, the way CloudWatch does."),
      list2.el
    );
    panel.querySelector("h2")?.append(count);
    main.replaceChildren(crumbs(["CloudWatch", "#/s/cloudwatch"], ["Alarms", null]), heading("Alarms", "Each one watches a metric and changes state when it crosses its threshold."), panel, below);
    void load();
    let loaded = Date.now();
    return () => {
      if (Date.now() - loaded > 1e4 && main.contains(panel)) {
        loaded = Date.now();
        void load();
      }
    };
  }

  // dashboards.ts
  function widgetLines(properties) {
    const out = [];
    let before = [];
    for (const row of properties.metrics ?? []) {
      if (!Array.isArray(row)) continue;
      const options = typeof row[row.length - 1] === "object" ? row[row.length - 1] : {};
      let parts = row.filter((p) => typeof p === "string");
      if (parts[0] === "...") {
        const rest = parts.slice(1);
        parts = [...before.slice(0, Math.max(0, before.length - rest.length)), ...rest];
      }
      parts = parts.map((p, i) => p === "." ? before[i] ?? p : p);
      before = parts;
      if (options.expression || options.visible === false || parts.length < 2) continue;
      const [namespace, metric, ...pairs] = parts;
      const dimensions = {};
      for (let i = 0; i + 1 < pairs.length; i += 2) dimensions[pairs[i]] = pairs[i + 1];
      out.push({
        label: String(options.label ?? (pairs.length ? `${metric} · ${pairs.filter((_, i) => i % 2).join(", ")}` : metric)),
        namespace,
        metric,
        dimensions,
        stat: String(options.stat ?? properties.stat ?? "Average")
      });
    }
    return out;
  }
  function markdown(text) {
    return h(
      "div",
      { class: "markdown" },
      text.split("\n").map((line2) => {
        const heading2 = /^(#{1,3})\s+(.*)$/.exec(line2);
        return heading2 ? h(heading2[1].length === 1 ? "h2" : "h3", null, heading2[2]) : line2.trim() ? h("p", null, line2) : null;
      })
    );
  }
  function list(main) {
    let rows = [];
    const shown2 = table(
      ["Name", "Last changed", "Size"],
      () => rows.map((d) => ({
        key: String(d.DashboardName),
        cells: [String(d.DashboardName), new Date(Number(d.LastModified) * 1e3).toLocaleString(), `${Number(d.Size ?? 0).toLocaleString()} bytes`],
        open: () => location.hash = `#/s/cloudwatch/dashboards/${encodeURIComponent(String(d.DashboardName))}`
      })),
      () => empty("No dashboards yet", "Choose metrics on the Metrics page and add them to one, or put one from your code:", "aws cloudwatch put-dashboard --dashboard-name shop --dashboard-body file://dashboard.json")
    );
    const count = h("span", { class: "count" }, " (0)");
    const panel = container("Dashboards", { actions: [iconButton("chart", "Choose metrics", () => location.hash = "#/s/cloudwatch/metrics")] }, shown2.el);
    panel.querySelector("h2")?.append(count);
    main.replaceChildren(crumbs(["CloudWatch", "#/s/cloudwatch"], ["Dashboards", null]), heading("Dashboards", "Graphs of chosen metrics, kept together."), panel);
    void (async () => {
      try {
        rows = (await cloudwatch("ListDashboards", {})).DashboardEntries ?? [];
      } catch (e) {
        notice(e.message, "bad");
      }
      count.textContent = ` (${rows.length})`;
      shown2.update();
    })();
    return () => {
    };
  }
  function dashboard(main, name) {
    const picker = rangePicker(() => void draw());
    const grid = h("div", { class: "dashboard" });
    let body = {};
    let source = "";
    let loaded = 0;
    async function draw() {
      loaded = Date.now();
      const widgets = [...body.widgets ?? []].sort((a, b) => Number(a.y ?? 0) - Number(b.y ?? 0) || Number(a.x ?? 0) - Number(b.x ?? 0));
      const [, span, period] = picker.chosen();
      const lines = widgets.map((w) => w.type === "metric" ? widgetLines(w.properties ?? {}) : []);
      let values = [];
      let times = [];
      try {
        ({ times, values } = await readLines(lines.flat(), span, period));
      } catch (e) {
        notice(e.message, "bad");
      }
      let next = 0;
      grid.replaceChildren(
        ...widgets.map((w, i) => {
          const span24 = Math.min(24, Math.max(3, Number(w.width ?? 6)));
          const style = `grid-column: span ${span24}`;
          const p = w.properties ?? {};
          if (w.type === "text") return h("div", { class: "graph text-widget", style }, markdown(String(p.markdown ?? "")));
          if (w.type !== "metric") return h("div", { class: "graph", style }, h("h3", null, p.title ?? w.type), h("div", { class: "graph-empty" }, `A ${w.type} widget: not drawn here yet`));
          const drawn = lines[i].map((l, k) => ({ label: `${l.label}${lines[i].some((o) => o.stat !== l.stat) ? ` (${l.stat})` : ""}`, color: COLORS[k % COLORS.length], values: values[next++] ?? [] }));
          const about = [...new Set(lines[i].map((l) => l.namespace))].join(", ") + ` · ${[...new Set(lines[i].map((l) => l.stat))].join(", ")}`;
          const card = graphCard(p.title ?? lines[i][0]?.metric ?? "Graph", about, times, drawn, span > 86400, { width: span24 * 45 });
          card.setAttribute("style", style);
          return card;
        })
      );
      if (!widgets.length) grid.replaceChildren(empty("This dashboard has no widgets", "Add graphs from the Metrics page."));
    }
    async function load() {
      try {
        const answer = await cloudwatch("GetDashboard", { DashboardName: name });
        source = String(answer.DashboardBody ?? "{}");
        body = JSON.parse(source);
      } catch (e) {
        grid.replaceChildren(empty("Couldn't read the dashboard", e.message));
        return;
      }
      await draw();
    }
    main.replaceChildren(
      crumbs(["CloudWatch", "#/s/cloudwatch"], ["Dashboards", "#/s/cloudwatch/dashboards"], [name, null]),
      heading(
        name,
        ["A dashboard put with ", h("code", null, "put-dashboard"), ": its metric widgets drawn as graphs."],
        picker.el,
        iconButton("refresh", "Refresh", () => void load()),
        button("View source", () => openDrawer(name, h("pre", null, JSON.stringify(JSON.parse(source || "{}"), null, 2)))),
        iconButton(
          "trash",
          "Delete",
          () => confirmDanger({
            title: `Delete dashboard ${name}?`,
            warning: "The dashboard is deleted; the metrics it shows are kept.",
            typeName: name,
            action: "Delete",
            run: async () => {
              await cloudwatch("DeleteDashboards", { DashboardNames: [name] });
              notice(`Deleted dashboard ${name}`);
              location.hash = "#/s/cloudwatch/dashboards";
            }
          })
        )
      ),
      grid
    );
    void load();
    return () => {
      if (Date.now() - loaded > 15e3 && main.contains(grid)) void draw();
    };
  }
  function dashboardsPage(main, name) {
    return name ? dashboard(main, name) : list(main);
  }

  // metrics.ts
  var STATS = ["Sum", "Average", "Minimum", "Maximum", "SampleCount", "p50", "p90", "p99"];
  var ROWS = 50;
  var MOST = COLORS.length;
  function natural(name) {
    return /latency|time|duration|age|size|bytes|utilization|percent/i.test(name) ? "Average" : "Sum";
  }
  function metricsPage(main, opened) {
    let all = [];
    let namespace = opened;
    const chosen = [];
    const stat = h("select", { class: "input", "aria-label": "Statistic" }, h("option", { value: "" }, "Statistic: each its own"), STATS.map((s2) => h("option", { value: s2 }, s2)));
    const picker = rangePicker(() => void draw());
    const find = filterBox(() => list2.update(), "Find by name or dimension");
    const plot = h("div", { class: "metric-plot" });
    const legend = h("div", { class: "graph-legend" });
    const spaces = h("div", { class: "namespaces" });
    const listTitle = h("h2");
    const alarmButton = iconButton("bell", "Create alarm", () => alarm());
    const dashButton = iconButton("grid", "Add to dashboard", () => addToDashboard());
    const lines = () => chosen.map((key) => all.find((m) => m.key === key)).filter((m) => Boolean(m)).map((m) => ({
      label: `${m.name}${Object.keys(m.dimensions).length ? ` · ${Object.values(m.dimensions).join(", ")}` : ""}`,
      namespace: m.namespace,
      metric: m.name,
      dimensions: m.dimensions,
      stat: stat.value || natural(m.name)
    }));
    async function draw() {
      const shown2 = lines();
      alarmButton.disabled = dashButton.disabled = !shown2.length;
      if (!shown2.length) {
        plot.replaceChildren(empty("Choose metrics to graph", "Tick one or more in the list below: they're drawn here together."));
        legend.replaceChildren();
        return;
      }
      const [, span, period] = picker.chosen();
      try {
        const { times, values } = await readLines(shown2, span, period);
        const drawn = shown2.map((l, i) => ({ label: `${l.label} (${l.stat})`, color: COLORS[i % COLORS.length], values: values[i] }));
        plot.replaceChildren(chart(times, drawn, span > 86400, { width: 1e3, height: 260 }));
        legend.replaceChildren(...drawn.map((d) => h("span", null, h("i", { style: `background:${d.color}` }), d.label)));
      } catch (e) {
        plot.replaceChildren(empty("Couldn't read the metrics", e.message));
      }
    }
    const inSpace = () => all.filter((m) => m.namespace === namespace);
    const list2 = table(
      ["Metric", "Dimensions"],
      () => {
        const text = find.value.trim().toLowerCase();
        return inSpace().filter((m) => !text || `${m.name} ${dimensionText(m.dimensions)}`.toLowerCase().includes(text)).sort((a, b) => Number(chosen.includes(b.key)) - Number(chosen.includes(a.key))).slice(0, ROWS).map((m) => ({
          key: m.key,
          cells: [m.name, dimensionText(m.dimensions) || "-"],
          mono: [1],
          open: () => toggle(m.key)
        }));
      },
      () => all.length ? empty("No metrics match") : empty("No metrics yet", "Every request to ferrocloud makes some; your code can put its own:", "aws cloudwatch put-metric-data --namespace MyApp --metric-name Signups --value 1"),
      {
        select: true,
        // Finding other metrics keeps the chosen ones on the graph.
        keep: true,
        onSelect: (keys) => {
          const now = keys.map(String);
          for (const k of [...chosen]) if (!now.includes(k)) chosen.splice(chosen.indexOf(k), 1);
          for (const k of now) if (!chosen.includes(k)) chosen.push(k);
          if (chosen.length > MOST) notice(`The graph shows the first ${MOST} chosen`);
          chosen.splice(MOST);
          void draw();
        }
      }
    );
    function toggle(key) {
      list2.el.querySelector(`tr[data-key="${CSS.escape(key)}"] td.pick input`)?.click();
    }
    function spacesView() {
      const counts2 = /* @__PURE__ */ new Map();
      for (const m of all) counts2.set(m.namespace, (counts2.get(m.namespace) ?? 0) + 1);
      const names = [...counts2.keys()].sort((a, b) => a === "ferrocloud" ? -1 : b === "ferrocloud" ? 1 : a.localeCompare(b));
      if (!names.includes(namespace)) namespace = names[0] ?? "";
      spaces.replaceChildren(
        ...names.map(
          (n) => h(
            "button",
            {
              type: "button",
              class: `namespace${n === namespace ? " on" : ""}`,
              onclick: () => {
                namespace = n;
                history.replaceState(null, "", `#/s/cloudwatch/metrics/${encodeURIComponent(n)}`);
                spacesView();
                list2.update();
              }
            },
            h("b", null, n),
            h("small", null, `${counts2.get(n)} metrics`)
          )
        )
      );
      listTitle.replaceChildren(namespace || "Metrics", h("span", { class: "count" }, ` (${inSpace().length})`));
    }
    async function load() {
      try {
        const found = await listMetrics({});
        all = found.map((m) => {
          const dimensions = dimensionsOf(m.Dimensions);
          return { key: `${m.Namespace}|${m.MetricName}|${dimensionText(dimensions)}`, namespace: String(m.Namespace), name: String(m.MetricName), dimensions };
        }).sort((a, b) => a.name.localeCompare(b.name) || a.key.localeCompare(b.key));
      } catch (e) {
        notice(e.message, "bad");
      }
      spacesView();
      list2.update();
    }
    function alarm() {
      const shown2 = lines();
      const first = all.find((m) => m.key === chosen[0]);
      const prefix = first ? (Object.values(first.dimensions).pop() ?? first.namespace).toLowerCase().replace(/[^a-z0-9]+/g, "-") : "alarm";
      createAlarm({ prefix, metrics: shown2 }, () => location.hash = "#/s/cloudwatch/alarms");
    }
    async function addToDashboard() {
      const shown2 = lines();
      let names = [];
      try {
        names = ((await cloudwatch("ListDashboards", {})).DashboardEntries ?? []).map((d) => String(d.DashboardName));
      } catch {
        names = [];
      }
      const which = h("select", { class: "input" }, names.map((n) => h("option", { value: n }, n)), h("option", { value: "" }, "A new dashboard…"));
      const fresh = textInput({ value: names.length ? "" : "my-dashboard", mono: true });
      const freshField = field2("New dashboard's name", fresh);
      freshField.el.hidden = names.length > 0;
      which.addEventListener("change", () => freshField.el.hidden = which.value !== "");
      const title = textInput({ value: shown2.length === 1 ? shown2[0].label : `${shown2[0].metric} and ${shown2.length - 1} more` });
      dialog({
        title: "Add to dashboard",
        body: [field2("Dashboard", which).el, freshField.el, field2("Graph's title", title).el],
        action: "Add",
        confirm: async () => {
          const name = which.value || fresh.value.trim();
          if (!name) throw new Error("Give the new dashboard a name.");
          let body = { widgets: [] };
          if (which.value) body = JSON.parse((await cloudwatch("GetDashboard", { DashboardName: name })).DashboardBody ?? "{}");
          body.widgets = body.widgets ?? [];
          const y = body.widgets.reduce((m, w) => Math.max(m, Number(w.y ?? 0) + Number(w.height ?? 6)), 0);
          const [, , period] = picker.chosen();
          body.widgets.push({
            type: "metric",
            x: body.widgets.length % 3 * 8,
            y,
            width: 8,
            height: 6,
            properties: {
              title: title.value || shown2[0].label,
              region: state.health?.region ?? "us-east-1",
              period,
              stat: shown2[0].stat,
              metrics: shown2.map((l) => [l.namespace, l.metric, ...Object.entries(l.dimensions).flat(), ...l.stat !== shown2[0].stat ? [{ stat: l.stat }] : []])
            }
          });
          await cloudwatch("PutDashboard", { DashboardName: name, DashboardBody: JSON.stringify(body) });
          notice(`Added to dashboard ${name}`);
          location.hash = `#/s/cloudwatch/dashboards/${encodeURIComponent(name)}`;
        }
      });
    }
    stat.addEventListener("change", () => void draw());
    const graphPanel = container(
      "Graph",
      { actions: [stat, picker.el, iconButton("refresh", "Refresh", () => void draw())] },
      h("div", { class: "body" }, plot, legend)
    );
    const listPanel = h(
      "section",
      { class: "container" },
      h("header", null, listTitle, h("div", { class: "actions" }, find)),
      list2.el,
      h("p", { class: "muted graph-note" }, `Up to ${ROWS} shown; find by name or dimension for the rest.`)
    );
    main.replaceChildren(
      crumbs(["CloudWatch", "#/s/cloudwatch"], ["Metrics", null]),
      heading("Metrics", ["Every metric ferrocloud keeps: its own, the services', and what your code puts with ", h("code", null, "put-metric-data"), "."], dashButton, alarmButton),
      graphPanel,
      h("div", { class: "metrics-layout" }, container("Namespaces", {}, h("div", { class: "body" }, spaces)), listPanel)
    );
    void load().then(() => draw());
    return () => {
    };
  }

  // cloudwatch.ts
  function resourceHref(svc, resource) {
    const r = encodeURIComponent(resource);
    if (svc === "dynamodb") return `#/s/dynamodb/${r}/monitoring`;
    if (svc === "s3") return `#/s/s3/${r}/`;
    if (svc === "sqs") return `#/s/sqs/${r}`;
    if (svc === "rds") return `#/s/rds/databases/${r}/monitoring`;
    return null;
  }
  var own = (metric, dimensions, stat) => ({ label: metric, namespace: "ferrocloud", metric, dimensions, stat });
  function total(lines) {
    const out = [];
    for (const values of lines) values.forEach((v, i) => out[i] = (out[i] ?? 0) + (v ?? 0));
    return out;
  }
  var sum = (values) => values.reduce((a, v) => a + (v ?? 0), 0);
  function overview(main) {
    const picker = rangePicker(() => void load());
    const cards = h("div", { class: "graphs overview-cards" });
    const services2 = h("div");
    const resources2 = h("div");
    let loaded = 0;
    async function load() {
      loaded = Date.now();
      const [, span, period] = picker.chosen();
      try {
        const [metrics, alarms] = await Promise.all([listMetrics({ Namespace: "ferrocloud", MetricName: "Requests" }), cloudwatch("DescribeAlarms", { MaxRecords: 100 })]);
        const names = (n) => metrics.map((m) => m.Dimensions ?? []).filter((d) => d.length === n && d.some((x) => x.Name === "Service") && (n === 1 || d.some((x) => x.Name === "Resource")));
        const svcs = [...new Set(names(1).map((d) => d[0].Value))].sort();
        const pairs = names(2).map((d) => [d.find((x) => x.Name === "Service")?.Value, d.find((x) => x.Name === "Resource")?.Value]);
        const lines = svcs.flatMap((s2) => [own("Requests", { Service: s2 }, "Sum"), own("Errors", { Service: s2 }, "Sum"), own("Latency", { Service: s2 }, "Average")]);
        const { times, values } = await readLines(lines, span, period);
        const of = (i, k) => values[i * 3 + k];
        const requests = total(svcs.map((_, i) => of(i, 0)));
        const errors = total(svcs.map((_, i) => of(i, 1)));
        const whole = pairs.flatMap(([s2, r]) => [own("Requests", { Service: s2, Resource: r }, "Sum"), own("Errors", { Service: s2, Resource: r }, "Sum")]);
        const counted = whole.length ? (await readLines(whole, span, span)).values : [];
        const all = alarms.MetricAlarms ?? [];
        const by = (state2) => all.filter((a) => a.StateValue === state2);
        const firing = by("ALARM");
        cards.replaceChildren(
          h(
            "div",
            { class: "graph" },
            h("h3", null, "Alarms"),
            h("div", { class: "graph-about" }, "Right now"),
            h(
              "div",
              { class: "figures" },
              h("div", null, h("span", { class: "muted" }, "In alarm"), h("b", { class: firing.length ? "bad" : null }, firing.length)),
              h("div", null, h("span", { class: "muted" }, "OK"), h("b", { class: "ok" }, by("OK").length)),
              h("div", null, h("span", { class: "muted" }, "Insufficient data"), h("b", null, by("INSUFFICIENT_DATA").length))
            ),
            firing.length ? h("div", { class: "firing" }, firing.slice(0, 3).map((a) => h("a", { href: `#/s/cloudwatch/alarms/${encodeURIComponent(a.AlarmName)}`, class: "status bad" }, a.AlarmName))) : h("p", { class: "muted" }, all.length ? "Nothing in alarm." : "No alarms yet.")
          ),
          graphCard("Requests", "Per period, all services", times, [{ label: "Requests", color: COLORS[0], values: requests }], span > 86400),
          graphCard("Errors", "Per period: 4xx and 5xx", times, [{ label: "Errors", color: COLORS[2], values: errors }], span > 86400)
        );
        const rows = svcs.map((s2, i) => {
          const req = sum(of(i, 0));
          const err = sum(of(i, 1));
          const weighted = of(i, 2).reduce((a, v, t) => a + (v ?? 0) * (of(i, 0)[t] ?? 0), 0);
          return { s: s2, req, err, latency: req ? weighted / req : null, i };
        });
        const serviceTable = table(
          ["Service", "Requests", "", "Error rate", "", "Latency (average)"],
          () => rows.map((r) => ({
            key: r.s,
            cells: [
              h("a", { href: `#/s/${r.s}` }, service(r.s)?.title ?? r.s),
              r.req.toLocaleString(),
              sparkline(of(r.i, 0), COLORS[0]),
              h("span", { class: r.req && r.err / r.req > 0.01 ? "bad" : null }, r.req ? `${(r.err / r.req * 100).toFixed(1)}%` : "-"),
              sparkline(of(r.i, 1), COLORS[2]),
              r.latency == null ? "-" : `${number(r.latency)} ms`
            ],
            open: () => location.hash = `#/s/${r.s}`
          })),
          () => empty("No requests yet", "Every request to ferrocloud is counted here as it happens.")
        );
        services2.replaceChildren(
          container("Services", {}, h("p", { class: "muted graph-note" }, `Requests, errors and latency over the last ${picker.chosen()[0]}. Open one for its own pages.`), serviceTable.el)
        );
        const busiest = pairs.map(([s2, r], i) => ({ s: s2, r, req: sum(counted[i * 2] ?? []), err: sum(counted[i * 2 + 1] ?? []) })).filter((x) => x.req > 0).sort((a, b) => b.req - a.req).slice(0, 10);
        const resourceTable = table(
          ["Service", "Resource", "Requests", "Error rate"],
          () => busiest.map((x) => {
            const href = resourceHref(x.s, x.r);
            return {
              key: `${x.s}/${x.r}`,
              cells: [service(x.s)?.title ?? x.s, href ? h("a", { href }, x.r) : x.r, x.req.toLocaleString(), `${(x.err / x.req * 100).toFixed(1)}%`],
              open: () => {
                if (href) location.hash = href;
              }
            };
          }),
          () => empty("No resources used yet", "Buckets, queues and tables show here once requests name them.")
        );
        resources2.replaceChildren(
          container("Busiest resources", {}, h("p", { class: "muted graph-note" }, "Buckets, queues and tables by requests. Open one for its Monitoring."), resourceTable.el)
        );
      } catch (e) {
        cards.replaceChildren(empty("Couldn't read the metrics", e.message));
      }
    }
    main.replaceChildren(
      crumbs(["CloudWatch", "#/s/cloudwatch"], ["Overview", null]),
      heading("Overview", "How much each service worked, and how well: every request to ferrocloud is counted as it happens.", picker.el, iconButton("refresh", "Refresh", () => void load())),
      cards,
      services2,
      resources2
    );
    void load();
    return () => {
      if (Date.now() - loaded > 15e3 && main.contains(cards)) void load();
    };
  }
  var cloudwatchBrowser = {
    nav: [
      { label: "Overview", path: "" },
      { label: "Metrics", path: "metrics", listing: "Metrics" },
      { label: "Alarms", path: "alarms", listing: "Alarms" },
      { label: "Dashboards", path: "dashboards", listing: "Dashboards" }
    ],
    page: (main, path) => {
      const [page, ...rest] = path.split("/");
      const name = decodeURIComponent(rest.join("/"));
      if (page === "metrics") return metricsPage(main, name);
      if (page === "alarms") return alarmsPage(main, name);
      if (page === "dashboards") return dashboardsPage(main, name);
      return overview(main);
    }
  };

  // items.ts
  var PAGE = 50;
  var COLUMNS = 10;
  function plain(v) {
    const [type, x] = Object.entries(v)[0] ?? ["NULL", true];
    switch (type) {
      case "N":
        return Number(x);
      case "NS":
        return x.map(Number);
      case "NULL":
        return null;
      case "L":
        return x.map(plain);
      case "M":
        return Object.fromEntries(Object.entries(x).map(([k, inner]) => [k, plain(inner)]));
      default:
        return x;
    }
  }
  function typed(x) {
    if (x === null) return { NULL: true };
    if (typeof x === "string") return { S: x };
    if (typeof x === "number") return { N: String(x) };
    if (typeof x === "boolean") return { BOOL: x };
    if (Array.isArray(x)) return { L: x.map(typed) };
    return { M: Object.fromEntries(Object.entries(x).map(([k, inner]) => [k, typed(inner)])) };
  }
  function shown(v) {
    if (!v) return "";
    const [type, x] = Object.entries(v)[0] ?? ["", ""];
    if (type === "S" || type === "N" || type === "B") return String(x);
    if (type === "BOOL") return String(x);
    if (type === "NULL") return "null";
    if (type === "SS" || type === "NS" || type === "BS") return `{ ${x.join(", ")} }`;
    return JSON.stringify(plain(v));
  }
  var TYPES = [
    ["S", "String"],
    ["N", "Number"],
    ["BOOL", "Boolean"],
    ["NULL", "Null"],
    ["SS", "String set"],
    ["NS", "Number set"],
    ["B", "Binary (base64)"],
    ["L", "List (JSON)"],
    ["M", "Map (JSON)"]
  ];
  var NUMBER = /^-?(\d+\.?\d*|\.\d+)([eE][-+]?\d+)?$/;
  function fromRow(type, text) {
    const t = text.trim();
    switch (type) {
      case "S":
        return text ? { S: text } : "A string can't be empty.";
      case "N":
        return NUMBER.test(t) ? { N: t } : "A number, like 42 or -3.5.";
      case "B":
        return /^[A-Za-z0-9+/]+={0,2}$/.test(t) ? { B: t } : "Base64, like aGVsbG8=.";
      case "BOOL":
        return t === "true" || t === "false" ? { BOOL: t === "true" } : "true or false.";
      case "NULL":
        return { NULL: true };
      case "SS":
      case "NS": {
        const parts = [...new Set(t.split(",").map((p) => p.trim()).filter(Boolean))];
        if (!parts.length) return "One or more values, with commas between them.";
        if (type === "NS" && !parts.every((p) => NUMBER.test(p))) return "Numbers, with commas between them.";
        return { [type]: parts };
      }
      default: {
        try {
          const x = JSON.parse(t);
          if (type === "L" && !Array.isArray(x)) return 'A JSON list, like [1, "two"].';
          if (type === "M" && (typeof x !== "object" || x === null || Array.isArray(x))) return 'A JSON object, like {"a": 1}.';
          return typed(x);
        } catch {
          return "JSON that can be read.";
        }
      }
    }
  }
  function toRow(v) {
    const [type, x] = Object.entries(v)[0] ?? ["S", ""];
    if (type === "SS" || type === "NS") return [type, x.join(", ")];
    if (type === "L" || type === "M") return [type, JSON.stringify(plain(v))];
    if (type === "NULL") return ["NULL", ""];
    if (type === "BS") return ["L", JSON.stringify(x)];
    return [type, String(x)];
  }
  function keyText(info2, item) {
    return JSON.stringify([item[info2.hash.name], info2.range ? item[info2.range.name] : null]);
  }
  function keyOf(info2, item) {
    const key = { [info2.hash.name]: item[info2.hash.name] };
    if (info2.range) key[info2.range.name] = item[info2.range.name];
    return key;
  }
  function select2(options, chosen) {
    return h("select", { class: "input" }, options.map(([value, label]) => h("option", { value, selected: value === chosen }, label)));
  }
  function segmented(labels, chosen, onChange) {
    let current2 = chosen;
    const buttons = labels.map(
      (label, i) => h("button", {
        type: "button",
        class: i === chosen ? "on" : null,
        onclick: () => {
          current2 = i;
          buttons.forEach((b, j) => b.classList.toggle("on", j === i));
          onChange(i);
        }
      }, label)
    );
    return { el: h("div", { class: "segmented", role: "group" }, buttons), value: () => current2 };
  }
  function itemsPath(info2, rest = "items") {
    return `#/s/dynamodb/${encodeURIComponent(info2.name)}/${rest}`;
  }
  var KEY_CONDITIONS = [
    ["=", "Equal to"],
    ["<", "Less than"],
    ["<=", "Less than or equal to"],
    [">", "Greater than"],
    [">=", "Greater than or equal to"],
    ["between", "Between"],
    ["begins_with", "Begins with"]
  ];
  var FILTER_CONDITIONS = [
    ["=", "Equal to"],
    ["<>", "Not equal to"],
    ["<", "Less than"],
    ["<=", "Less than or equal to"],
    [">", "Greater than"],
    [">=", "Greater than or equal to"],
    ["contains", "Contains"],
    ["begins_with", "Begins with"],
    ["exists", "Exists"],
    ["not_exists", "Not exists"]
  ];
  function explore(info2) {
    const mode = segmented(["Scan", "Query"], 0, () => shape());
    const source = select2([["", `Table: ${info2.name}`], ...info2.indexes.map((i) => [i.name, `Index: ${i.name}`])]);
    const keys = () => {
      const index = info2.indexes.find((i) => i.name === source.value);
      return index ? { hash: index.hash, range: index.range } : { hash: info2.hash, range: info2.range };
    };
    const hashValue = textInput({ mono: true });
    const rangeOp = select2(KEY_CONDITIONS);
    const rangeValue = textInput({ mono: true });
    const rangeTo = textInput({ mono: true, placeholder: "and" });
    const hashLabel = h("label");
    const rangeLabel = h("label");
    const queryFields = h(
      "div",
      { class: "two" },
      h("div", { class: "field" }, hashLabel, hashValue),
      h("div", { class: "field" }, rangeLabel, h("div", { class: "inline" }, rangeOp, rangeValue, rangeTo))
    );
    const problem = h("div", { class: "alert bad", hidden: true });
    const filters = [];
    const filterRows = h("div", { class: "filters" });
    const addFilter = () => {
      const f = {
        el: h("div", { class: "filter-row" }),
        name: textInput({ placeholder: "Attribute name", mono: true }),
        op: select2(FILTER_CONDITIONS),
        type: select2([["S", "String"], ["N", "Number"], ["BOOL", "Boolean"]]),
        value: textInput({ placeholder: "Value", mono: true })
      };
      f.op.addEventListener("change", () => {
        const needs = !f.op.value.endsWith("exists");
        f.value.hidden = f.type.hidden = !needs;
      });
      f.el.append(f.name, f.op, f.type, f.value, button("Remove", () => {
        filters.splice(filters.indexOf(f), 1);
        f.el.remove();
      }));
      filters.push(f);
      filterRows.append(f.el);
    };
    const shape = () => {
      const query2 = mode.value() === 1;
      queryFields.hidden = !query2;
      const k = keys();
      hashLabel.textContent = `${k.hash.name} (Partition key)`;
      rangeLabel.replaceChildren(k.range ? `${k.range.name} (Sort key)` : "No sort key", k.range ? h("span", { class: "optional" }, " - optional") : "");
      rangeOp.disabled = rangeValue.disabled = !k.range;
      rangeTo.hidden = rangeOp.value !== "between";
    };
    source.addEventListener("change", shape);
    rangeOp.addEventListener("change", shape);
    let found = [];
    let next = null;
    let read2 = 0;
    const summary2 = h("div", { class: "alert info", hidden: true });
    const columns = () => {
      const first = [info2.hash.name, ...info2.range ? [info2.range.name] : []];
      const others = /* @__PURE__ */ new Set();
      for (const item of found) for (const name of Object.keys(item)) if (!first.includes(name)) others.add(name);
      return [...first, ...[...others].sort().slice(0, COLUMNS)];
    };
    const byKey = () => new Map(found.map((item) => [keyText(info2, item), item]));
    const deleteButton = iconButton("trash", "Delete", () => removeChosen(), "danger");
    deleteButton.disabled = true;
    const list2 = table(
      columns,
      () => {
        const names = columns();
        return found.map((item) => ({
          key: keyText(info2, item),
          cells: names.map((n) => shown(item[n])),
          mono: names.map((_, i) => i),
          open: () => openItem(item)
        }));
      },
      () => empty(read2 ? "No items match" : "No items yet", read2 ? "Try other values or filters." : "Create one, or put one from your code:", read2 ? void 0 : `aws dynamodb put-item --table-name ${info2.name} --item '{"${info2.hash.name}": {"${info2.hash.type}": "1"}}'`),
      {
        select: true,
        onSelect: (chosen) => {
          deleteButton.disabled = !chosen.length;
          deleteButton.lastChild.textContent = chosen.length ? `Delete (${chosen.length})` : "Delete";
        }
      }
    );
    const more = button("Load more", () => void run(true));
    more.hidden = true;
    async function run(more_ = false) {
      problem.hidden = true;
      const names = {};
      const values = {};
      const name = (n) => {
        const id = `#n${Object.keys(names).length}`;
        names[id] = n;
        return id;
      };
      const value = (type, text) => {
        const v = type === "BOOL" ? { BOOL: text.trim() === "true" } : { [type]: type === "N" ? text.trim() : text };
        if (type === "N" && !NUMBER.test(text.trim())) throw new Error(`"${text}" isn't a number.`);
        const id = `:v${Object.keys(values).length}`;
        values[id] = v;
        return id;
      };
      const input = { TableName: info2.name, Limit: PAGE };
      try {
        if (source.value) input.IndexName = source.value;
        if (mode.value() === 1) {
          const k = keys();
          if (!hashValue.value) throw new Error(`A query needs a value for ${k.hash.name}.`);
          let condition2 = `${name(k.hash.name)} = ${value(k.hash.type, hashValue.value)}`;
          if (k.range && rangeValue.value) {
            const r = name(k.range.name);
            const op = rangeOp.value;
            condition2 += op === "between" ? ` AND ${r} BETWEEN ${value(k.range.type, rangeValue.value)} AND ${value(k.range.type, rangeTo.value)}` : op === "begins_with" ? ` AND begins_with(${r}, ${value(k.range.type, rangeValue.value)})` : ` AND ${r} ${op} ${value(k.range.type, rangeValue.value)}`;
          }
          input.KeyConditionExpression = condition2;
        }
        const parts = filters.filter((f) => f.name.value.trim()).map((f) => {
          const n = name(f.name.value.trim());
          const op = f.op.value;
          if (op === "exists") return `attribute_exists(${n})`;
          if (op === "not_exists") return `attribute_not_exists(${n})`;
          const v = value(f.type.value, f.value.value);
          return op === "contains" || op === "begins_with" ? `${op}(${n}, ${v})` : `${n} ${op} ${v}`;
        });
        if (parts.length) input.FilterExpression = parts.join(" AND ");
      } catch (e) {
        problem.textContent = e.message;
        problem.hidden = false;
        return;
      }
      if (Object.keys(names).length) input.ExpressionAttributeNames = names;
      if (Object.keys(values).length) input.ExpressionAttributeValues = values;
      if (more_ && next) input.ExclusiveStartKey = next;
      try {
        const answer = await dynamodb(mode.value() === 1 ? "Query" : "Scan", input);
        found = more_ ? found.concat(answer.Items ?? []) : answer.Items ?? [];
        read2 = (more_ ? read2 : 0) + (answer.ScannedCount ?? 0);
        next = answer.LastEvaluatedKey ?? null;
      } catch (e) {
        problem.textContent = e.message;
        problem.hidden = false;
        return;
      }
      more.hidden = !next;
      summary2.hidden = false;
      summary2.textContent = `Completed. Items returned: ${found.length} · Items read: ${read2}${next ? " · More to load" : ""}`;
      list2.update();
      const count = results.querySelector("h2 .count");
      if (count) count.textContent = ` (${found.length}${next ? "+" : ""})`;
    }
    function openItem(item) {
      const key = encodeURIComponent(JSON.stringify(keyOf(info2, item)));
      const text = JSON.stringify(item, null, 2);
      openDrawer(
        shown(item[info2.hash.name]) + (info2.range ? ` · ${shown(item[info2.range.name])}` : ""),
        h(
          "div",
          { class: "actions" },
          iconButton("sliders", "Edit", () => location.hash = itemsPath(info2, `+edit/${key}`), "primary"),
          iconButton("copy", "Duplicate", () => location.hash = itemsPath(info2, `+copy/${key}`)),
          iconButton("trash", "Delete", () => removeItems([item]), "danger")
        ),
        h("h3", null, "Item", button([" Copy JSON"], (e) => void copy(text, e.currentTarget), "link")),
        h("pre", null, text)
      );
    }
    function removeItems(items2) {
      confirmDanger({
        title: items2.length === 1 ? "Delete this item?" : `Delete ${items2.length} items?`,
        warning: "Deleted items can't be brought back.",
        typeName: items2.length > 1 ? "delete" : void 0,
        action: "Delete",
        run: async () => {
          for (let i = 0; i < items2.length; i += 25) {
            const requests = items2.slice(i, i + 25).map((item) => ({ DeleteRequest: { Key: keyOf(info2, item) } }));
            await dynamodb("BatchWriteItem", { RequestItems: { [info2.name]: requests } });
          }
          closeDrawer();
          notice(items2.length === 1 ? "Deleted the item" : `Deleted ${items2.length} items`);
          void run();
        }
      });
    }
    function removeChosen() {
      const all = byKey();
      removeItems(list2.selected().map((k) => all.get(String(k))).filter((x) => Boolean(x)));
    }
    const results = container(
      "Items returned",
      {
        count: 0,
        actions: [
          iconButton("refresh", "Refresh", () => void run()),
          deleteButton,
          iconButton("plus", "Create item", () => location.hash = itemsPath(info2, "+item"), "primary")
        ]
      },
      list2.el,
      h("div", { class: "more" }, more)
    );
    addFilter();
    shape();
    void run();
    return h(
      "div",
      null,
      container(
        "Scan or query items",
        { actions: [mode.el] },
        h(
          "div",
          { class: "body" },
          problem,
          h("div", { class: "two" }, field2("Table or index", source).el, h("div")),
          queryFields,
          h("h3", { class: "sub" }, "Filters ", h("span", { class: "optional" }, "- optional")),
          filterRows,
          h(
            "div",
            { class: "row-actions" },
            button("Add filter", addFilter),
            h("span", { class: "grow" }),
            button("Reset", () => {
              hashValue.value = rangeValue.value = rangeTo.value = "";
              filters.splice(0).forEach((f) => f.el.remove());
              addFilter();
              void run();
            }),
            button("Run", () => void run(), "primary")
          )
        )
      ),
      summary2,
      results
    );
  }
  async function editor(main, info2, what) {
    const [kind, keyJson] = [what.split("/")[0], decodeURIComponent(what.split("/").slice(1).join("/"))];
    const editing = kind === "+edit";
    let start4 = {};
    if (keyJson) {
      try {
        start4 = (await dynamodb("GetItem", { TableName: info2.name, Key: JSON.parse(keyJson) })).Item ?? {};
      } catch (e) {
        notice(e.message, "bad");
      }
    }
    const keyNames = [info2.hash, ...info2.range ? [info2.range] : []];
    const rows = [];
    const body = h("tbody");
    const addRow = (name, value, key) => {
      const [type, text] = value ? toRow(value) : [key?.type ?? "S", ""];
      const row = {
        el: h("tr"),
        name: textInput({ value: name, mono: true, placeholder: "Attribute name" }),
        value: textInput({ value: text, mono: true }),
        type: select2(key ? TYPES.filter(([t]) => t === key.type) : TYPES, type),
        error: h("div", { class: "field-error", hidden: true }),
        key: Boolean(key)
      };
      row.name.readOnly = row.key;
      row.value.readOnly = row.key && editing;
      const hideValue = () => row.value.hidden = row.type.value === "NULL";
      row.type.addEventListener("change", hideValue);
      hideValue();
      row.el.append(
        h("td", null, row.name),
        h("td", null, row.value, row.error),
        h("td", null, row.type),
        h(
          "td",
          null,
          key ? h("span", { class: "tag" }, key === info2.hash ? "Partition key" : "Sort key") : button("Remove", () => {
            rows.splice(rows.indexOf(row), 1);
            row.el.remove();
          }, "link")
        )
      );
      rows.push(row);
      body.append(row.el);
    };
    for (const k of keyNames) addRow(k.name, start4[k.name] ?? null, k);
    for (const [name, value] of Object.entries(start4)) if (!keyNames.some((k) => k.name === name)) addRow(name, value, null);
    const fromForm = () => {
      const item = {};
      let ok = true;
      for (const row of rows) {
        const name = row.name.value.trim();
        const value = fromRow(row.type.value, row.value.value);
        const problem = !name ? "A name is needed." : name in item ? "This name is used twice." : typeof value === "string" ? value : null;
        row.error.hidden = !problem;
        row.error.textContent = problem ? `⚠ ${problem}` : "";
        if (problem) ok = false;
        else item[name] = value;
      }
      return ok ? item : null;
    };
    const json = h("textarea", { class: "input mono code", rows: 16, spellcheck: "false" });
    const jsonError = h("div", { class: "field-error", hidden: true });
    const fromJson = () => {
      try {
        const item = JSON.parse(json.value);
        if (typeof item !== "object" || item === null || Array.isArray(item)) throw new Error("An object of attributes is needed.");
        for (const k of keyNames) if (!item[k.name]?.[k.type]) throw new Error(`${k.name} needs a ${k.type} value: {"${k.type}": "…"}.`);
        jsonError.hidden = true;
        return item;
      } catch (e) {
        jsonError.hidden = false;
        jsonError.textContent = `⚠ ${e.message}`;
        return null;
      }
    };
    const formView = h("div", null, h("table", { class: "attributes" }, h("thead", null, h("tr", null, h("th", null, "Attribute name"), h("th", null, "Value"), h("th", null, "Type"), h("th"))), body), h("div", { class: "row-actions" }, iconButton("plus", "Add attribute", () => addRow("", null, null))));
    const jsonView = h("div", { hidden: true }, h("p", { class: "muted" }, 'The item in DynamoDB JSON: each value with its type, like {"S": "text"} or {"N": "42"}.'), json, jsonError);
    const view = segmented(["Form", "JSON view"], 0, (i) => {
      if (i === 1) {
        const item = fromForm();
        if (!item) {
          notice("Fix the form first", "bad");
          view.el.querySelectorAll("button").forEach((b, j) => b.classList.toggle("on", j === 0));
          return;
        }
        json.value = JSON.stringify(item, null, 2);
      } else {
        const item = fromJson();
        if (!item) {
          view.el.querySelectorAll("button").forEach((b, j) => b.classList.toggle("on", j === 1));
          return;
        }
        rows.splice(0).forEach((r) => r.el.remove());
        for (const k of keyNames) addRow(k.name, item[k.name] ?? null, k);
        for (const [name, value] of Object.entries(item)) if (!keyNames.some((k) => k.name === name)) addRow(name, value, null);
      }
      formView.hidden = i === 1;
      jsonView.hidden = i === 0;
    });
    const jsonShown = () => !jsonView.hidden;
    const save = async () => {
      const item = jsonShown() ? fromJson() : fromForm();
      if (!item) return;
      const input = { TableName: info2.name, Item: item };
      if (!editing) {
        input.ConditionExpression = "attribute_not_exists(#k)";
        input.ExpressionAttributeNames = { "#k": info2.hash.name };
      }
      try {
        await dynamodb("PutItem", input);
      } catch (e) {
        const message = e.message;
        notice(/conditional/i.test(message) ? "An item with this key is already there: edit it instead." : message, "bad");
        return;
      }
      notice(editing ? "Saved the item" : "Created the item");
      location.hash = itemsPath(info2);
    };
    const title = editing ? "Edit item" : "Create item";
    main.replaceChildren(
      crumbs(["DynamoDB", "#/s/dynamodb"], ["Tables", "#/s/dynamodb"], [info2.name, itemsPath(info2)], [title, null]),
      heading(
        h("span", { class: "with-tile" }, serviceTile("dynamodb", 40), title),
        editing ? "Its key can't change; everything else can. Saved with PutItem." : "The key attributes come first; add any others. Saved with PutItem.",
        view.el
      ),
      container("Attributes", {}, h("div", { class: "body" }, formView, jsonView)),
      h("div", { class: "form-actions" }, button("Cancel", () => location.hash = itemsPath(info2), "link"), button(editing ? "Save changes" : "Create item", () => void save(), "primary"))
    );
  }

  // monitoring.ts
  var FRESH_MS = 15e3;
  function monitoring(graphs, alarms, note = "Every request is counted as it happens. Point at a graph to read its values.") {
    let loaded = 0;
    const grid = h("div", { class: "graphs" });
    const picker = rangePicker(() => void load());
    async function load() {
      loaded = Date.now();
      const [, span, period] = picker.chosen();
      try {
        const { times, drawn } = await read(graphs, span, period);
        grid.replaceChildren(
          ...graphs.map((graph, g) => graphCard(graph.title, `${graph.about}${period >= 300 ? `, per ${period / 60} minutes` : ""}`, times, drawn[g], span > 86400))
        );
      } catch (e) {
        grid.replaceChildren(empty("Couldn't read the metrics", e.message));
      }
      void loadAlarms();
    }
    let alarmRows = [];
    const alarmTable = table(
      ["Name", "State", "Metric", "Condition", "Last change"],
      () => alarmRows.map((a) => ({
        key: String(a.AlarmName),
        cells: [
          String(a.AlarmName),
          stateLabel(String(a.StateValue)),
          String(a.MetricName ?? "metric math"),
          condition(a),
          new Date(Number(a.StateUpdatedTimestamp) * 1e3).toLocaleString()
        ],
        open: () => openAlarm(a)
      })),
      () => empty("No alarms", "An alarm watches a metric and changes state when it crosses a threshold.")
    );
    async function loadAlarms() {
      try {
        const answer = await cloudwatch("DescribeAlarms", { MaxRecords: 100 });
        alarmRows = (answer.MetricAlarms ?? []).filter(
          (a) => alarms.owns(Object.fromEntries((a.Dimensions ?? []).map((d) => [d.Name, d.Value])))
        );
      } catch {
        alarmRows = [];
      }
      alarmTable.update();
      const count = el.querySelector(".alarms .count");
      if (count) count.textContent = ` (${alarmRows.length})`;
    }
    function openAlarm(a) {
      const name = String(a.AlarmName);
      openDrawer(
        name,
        stateLabel(String(a.StateValue)),
        h("h3", null, "Why"),
        h("p", null, String(a.StateReason ?? "")),
        h("dl", null, h("dt", null, "Metric"), h("dd", null, `${a.Namespace} ${a.MetricName}`), h("dt", null, "Condition"), h("dd", null, condition(a)), h("dt", null, "Updated"), h("dd", null, new Date(Number(a.StateUpdatedTimestamp) * 1e3).toLocaleString())),
        h(
          "div",
          { class: "actions" },
          iconButton("chart", "Open in CloudWatch", () => location.hash = `#/s/cloudwatch/alarms/${encodeURIComponent(name)}`),
          iconButton("trash", "Delete alarm", () => confirmDanger({
            title: `Delete alarm ${name}?`,
            warning: "The alarm and its history are deleted.",
            action: "Delete",
            run: async () => {
              await cloudwatch("DeleteAlarms", { AlarmNames: [name] });
              notice(`Deleted alarm ${name}`);
              void loadAlarms();
            }
          }), "danger")
        )
      );
    }
    const el = h(
      "div",
      null,
      container(
        "Monitoring",
        {
          info: "From CloudWatch",
          actions: [picker.el, iconButton("refresh", "Refresh", () => void load())]
        },
        h("div", { class: "body" }, h("p", { class: "muted graph-note" }, note), grid)
      ),
      h(
        "div",
        { class: "alarms" },
        container("Alarms", { count: 0, actions: [iconButton("bell", "Create alarm", () => createAlarm(alarms, () => void loadAlarms()))] }, alarmTable.el)
      )
    );
    void load();
    return {
      el,
      update() {
        if (Date.now() - loaded > FRESH_MS && el.isConnected) void load();
      }
    };
  }

  // dynamodb.ts
  var TABS = [
    ["overview", "Overview"],
    ["indexes", "Indexes"],
    ["monitoring", "Monitoring"],
    ["items", "Explore items"],
    ["settings", "Additional settings"]
  ];
  var KEY_TYPES = [
    ["S", "String"],
    ["N", "Number"],
    ["B", "Binary"]
  ];
  var NAME = /^[A-Za-z0-9_.-]{3,255}$/;
  var NAME_RULE = "Between 3 and 255 characters: letters, numbers, underscores (_), hyphens (-) and dots (.).";
  function select3(options, chosen) {
    return h("select", { class: "input" }, options.map(([value, label]) => h("option", { value, selected: value === chosen }, label)));
  }
  function tablePath(name, tab = "overview") {
    return `#/s/dynamodb/${encodeURIComponent(name)}/${tab}`;
  }
  function keyFrom(schema, definitions, role) {
    const name = schema.find((k) => k.KeyType === role)?.AttributeName;
    if (!name) return null;
    return { name, type: definitions.find((d) => d.AttributeName === name)?.AttributeType ?? "S" };
  }
  function info(table2) {
    const defs = table2.AttributeDefinitions ?? [];
    const indexes = [
      ...(table2.GlobalSecondaryIndexes ?? []).map((i) => ({ ...i, global: true })),
      ...(table2.LocalSecondaryIndexes ?? []).map((i) => ({ ...i, global: false }))
    ];
    return {
      name: table2.TableName,
      hash: keyFrom(table2.KeySchema, defs, "HASH"),
      range: keyFrom(table2.KeySchema, defs, "RANGE"),
      indexes: indexes.map((i) => ({
        name: i.IndexName,
        global: i.global,
        hash: keyFrom(i.KeySchema, defs, "HASH"),
        range: keyFrom(i.KeySchema, defs, "RANGE")
      }))
    };
  }
  var keyText2 = (k) => k ? `${k.name} (${k.type})` : "-";
  function tablePage(main, path) {
    const [encoded, ...rest] = path.split("/");
    const name = decodeURIComponent(encoded);
    const tab = rest.join("/") || "overview";
    main.replaceChildren(crumbs(["DynamoDB", "#/s/dynamodb"], ["Tables", "#/s/dynamodb"], [name, null]), heading(name, "Loading…"));
    let refresh = null;
    void (async () => {
      let described;
      try {
        described = (await dynamodb("DescribeTable", { TableName: name })).Table;
      } catch (e) {
        main.replaceChildren(
          crumbs(["DynamoDB", "#/s/dynamodb"], ["Tables", "#/s/dynamodb"], [name, null]),
          heading(name, ""),
          container("Not here", {}, empty("This table isn't here", e.message))
        );
        return;
      }
      const table_ = info(described);
      if (tab.startsWith("+")) {
        await editor(main, table_, tab);
        return;
      }
      const remove2 = () => confirmDanger({
        title: `Delete table ${name}?`,
        warning: `The table and its ${Number(described.ItemCount).toLocaleString()} items are deleted. This can't be undone.`,
        typeName: name,
        action: "Delete table",
        run: async () => {
          await dynamodb("DeleteTable", { TableName: name });
          notice(`Deleted table ${name}`);
          location.hash = "#/s/dynamodb";
        }
      });
      const tabs = h(
        "nav",
        { class: "tabs" },
        TABS.map(([id, label]) => h("a", { href: tablePath(name, id), class: id === tab ? "on" : null }, label))
      );
      let content;
      if (tab === "indexes") content = indexesTab(described, table_);
      else if (tab === "monitoring") {
        const view = tableMonitoring(name);
        refresh = view.update;
        content = view.el;
      } else if (tab === "items") content = explore(table_);
      else if (tab === "settings") content = settingsTab(described);
      else content = overview2(described, table_);
      main.replaceChildren(
        crumbs(["DynamoDB", "#/s/dynamodb"], ["Tables", "#/s/dynamodb"], [name, null]),
        heading(
          h("span", { class: "with-tile" }, serviceTile("dynamodb", 40), name),
          "Table",
          iconButton("trash", "Delete", remove2, "danger"),
          tab === "items" ? null : iconButton("search", "Explore table items", () => location.hash = tablePath(name, "items"), "primary")
        ),
        tabs,
        content
      );
    })();
    return () => refresh?.();
  }
  function figure(label, value) {
    return h("div", { class: "figure" }, h("span", null, label), h("strong", null, value));
  }
  function overview2(t, i) {
    const onDemand = t.BillingModeSummary?.BillingMode === "PAY_PER_REQUEST";
    const arn = String(t.TableArn);
    return container(
      "General information",
      {},
      h(
        "div",
        { class: "body" },
        h(
          "div",
          { class: "figures-row" },
          figure("Items", Number(t.ItemCount).toLocaleString()),
          figure("Size", bytes(Number(t.TableSizeBytes))),
          figure("Indexes", String(i.indexes.length))
        ),
        h(
          "dl",
          { class: "details" },
          h("dt", null, "Partition key"),
          h("dd", { class: "mono" }, keyText2(i.hash)),
          h("dt", null, "Sort key"),
          h("dd", { class: "mono" }, keyText2(i.range)),
          h("dt", null, "Status"),
          h("dd", null, h("span", { class: "status ok" }, "Active")),
          h("dt", null, "Capacity mode"),
          h("dd", null, onDemand ? "On-demand" : `Provisioned: ${t.ProvisionedThroughput?.ReadCapacityUnits} read, ${t.ProvisionedThroughput?.WriteCapacityUnits} write units`),
          h("dt", null, "ARN"),
          h("dd", { class: "mono" }, arn, button("Copy", (e) => void copy(arn, e.currentTarget), "link")),
          h("dt", null, "Created"),
          h("dd", null, new Date(Number(t.CreationDateTime) * 1e3).toLocaleString()),
          h("dt", null, "Deletion protection"),
          h("dd", null, t.DeletionProtectionEnabled ? "On" : "Off")
        )
      )
    );
  }
  function indexesTab(t, i) {
    const all = [...(t.GlobalSecondaryIndexes ?? []).map((x) => ({ ...x, global: true })), ...(t.LocalSecondaryIndexes ?? []).map((x) => ({ ...x, global: false }))];
    const list2 = table(
      ["Name", "Type", "Partition key", "Sort key", "Projected attributes", "Items", "Size"],
      () => all.map((x) => {
        const found = i.indexes.find((y) => y.name === x.IndexName);
        const projection = x.Projection?.ProjectionType === "INCLUDE" ? `Keys and ${x.Projection.NonKeyAttributes.join(", ")}` : x.Projection?.ProjectionType === "KEYS_ONLY" ? "Keys only" : "All";
        return {
          key: x.IndexName,
          cells: [x.IndexName, x.global ? "Global" : "Local", keyText2(found?.hash ?? null), keyText2(found?.range ?? null), projection, Number(x.ItemCount ?? 0).toLocaleString(), bytes(Number(x.IndexSizeBytes ?? 0))],
          mono: [2, 3],
          open: () => openDrawer(
            x.IndexName,
            h("pre", null, JSON.stringify(x, null, 2)),
            x.global ? h("div", { class: "actions" }, iconButton("trash", "Delete index", () => confirmDanger({
              title: `Delete index ${x.IndexName}?`,
              warning: "The table's items stay; only the index goes.",
              typeName: x.IndexName,
              action: "Delete index",
              run: async () => {
                await dynamodb("UpdateTable", { TableName: t.TableName, GlobalSecondaryIndexUpdates: [{ Delete: { IndexName: x.IndexName } }] });
                notice(`Deleted index ${x.IndexName}`);
                location.reload();
              }
            }), "danger")) : h("p", { class: "muted" }, "A local index is made with its table and stays as long as it does.")
          )
        };
      }),
      () => empty("No secondary indexes", "An index lets you query the table by other attributes.")
    );
    return container("Indexes", { count: all.length, actions: [iconButton("plus", "Create index", () => newIndex(t))] }, list2.el);
  }
  function indexForm() {
    const name = textInput({ mono: true, placeholder: "by-status" });
    const hash = textInput({ mono: true, placeholder: "status" });
    const hashType = select3(KEY_TYPES);
    const range = textInput({ mono: true, placeholder: "optional" });
    const rangeType = select3(KEY_TYPES);
    const projection = select3([["ALL", "All attributes"], ["KEYS_ONLY", "Keys only"]]);
    return {
      el: h(
        "div",
        { class: "index-form" },
        field2("Index name", name, { constraint: NAME_RULE }).el,
        field2("Partition key", h("div", { class: "inline" }, hash, hashType)).el,
        field2("Sort key", h("div", { class: "inline" }, range, rangeType), { optional: true }).el,
        field2("Projected attributes", projection).el
      ),
      read() {
        if (!NAME.test(name.value.trim())) return `Index name: ${NAME_RULE}`;
        if (!hash.value.trim()) return "An index needs a partition key.";
        return {
          name: name.value.trim(),
          hash: [hash.value.trim(), hashType.value],
          range: range.value.trim() ? [range.value.trim(), rangeType.value] : null,
          projection: projection.value
        };
      }
    };
  }
  function indexSpec(x) {
    const keys = [{ AttributeName: x.hash[0], KeyType: "HASH" }, ...x.range ? [{ AttributeName: x.range[0], KeyType: "RANGE" }] : []];
    return { IndexName: x.name, KeySchema: keys, Projection: { ProjectionType: x.projection } };
  }
  function newIndex(t) {
    const form = indexForm();
    dialog({
      title: "Create global index",
      body: [form.el],
      action: "Create index",
      confirm: async () => {
        const x = form.read();
        if (typeof x === "string") throw new Error(x);
        const definitions = [{ AttributeName: x.hash[0], AttributeType: x.hash[1] }, ...x.range ? [{ AttributeName: x.range[0], AttributeType: x.range[1] }] : []];
        const spec = indexSpec(x);
        if (t.BillingModeSummary?.BillingMode !== "PAY_PER_REQUEST") spec.ProvisionedThroughput = { ReadCapacityUnits: 5, WriteCapacityUnits: 5 };
        await dynamodb("UpdateTable", { TableName: t.TableName, AttributeDefinitions: definitions, GlobalSecondaryIndexUpdates: [{ Create: spec }] });
        notice(`Created index ${x.name}`);
        location.reload();
      }
    });
  }
  function tableMonitoring(name) {
    const resource = { Service: "dynamodb", Resource: name };
    const ns = "ferrocloud";
    const line2 = (label, metric, stat, namespace = ns, dimensions = resource) => ({ label, namespace, metric, dimensions, stat });
    return monitoring(
      [
        { title: "Requests", about: "Per minute, all operations", lines: [line2("Requests", "Requests", "Sum")] },
        { title: "Errors", about: "Per minute: 4xx and 5xx", lines: [line2("Errors", "Errors", "Sum")] },
        { title: "Latency", about: "Average, milliseconds", lines: [line2("Latency", "Latency", "Average")] },
        {
          title: "Reads and writes",
          about: "Capacity units per minute",
          lines: [
            line2("Read", "ConsumedReadCapacityUnits", "Sum", "AWS/DynamoDB", { TableName: name }),
            line2("Write", "ConsumedWriteCapacityUnits", "Sum", "AWS/DynamoDB", { TableName: name })
          ]
        },
        { title: "Requests by operation", about: "Per minute", split: { namespace: ns, metric: "Requests", dimensions: resource, by: "Operation", stat: "Sum" } },
        { title: "Conditional checks failed", about: "Per minute", lines: [line2("Failed", "ConditionalCheckFailedRequests", "Sum", "AWS/DynamoDB", { TableName: name })] }
      ],
      {
        prefix: name,
        metrics: [line2("Errors", "Errors", "Sum"), line2("Requests", "Requests", "Sum"), line2("Latency", "Latency", "Average")],
        owns: (d) => d.Service === "dynamodb" && d.Resource === name || d.TableName === name
      }
    );
  }
  function settingsTab(t) {
    const name = String(t.TableName);
    const ttl = h("div", { class: "body" }, "Loading…");
    const tags = h("div", { class: "body" }, "Loading…");
    const loadTtl = async () => {
      const answer = await dynamodb("DescribeTimeToLive", { TableName: name });
      const d = answer.TimeToLiveDescription ?? {};
      const on = d.TimeToLiveStatus === "ENABLED";
      ttl.replaceChildren(
        h("dl", { class: "details" }, h("dt", null, "Status"), h("dd", null, h("span", { class: `status ${on ? "ok" : "info"}` }, on ? "On" : "Off")), on ? [h("dt", null, "Attribute"), h("dd", { class: "mono" }, d.AttributeName)] : null),
        h("p", { class: "muted" }, "Items whose TTL attribute holds a time in the past (seconds since 1970) are deleted."),
        on ? button("Turn off", () => void setTtl(false, d.AttributeName)) : button("Turn on", () => {
          const attribute = textInput({ mono: true, value: "expires" });
          dialog({ title: "Turn on time to live", body: [field2("TTL attribute", attribute, { hint: "A Number attribute holding when the item expires, in seconds since 1970." }).el], action: "Turn on", confirm: () => setTtl(true, attribute.value.trim()) });
        }, "primary")
      );
    };
    const setTtl = async (on, attribute) => {
      await dynamodb("UpdateTimeToLive", { TableName: name, TimeToLiveSpecification: { Enabled: on, AttributeName: attribute } });
      notice(on ? "Time to live is on" : "Time to live is off");
      await loadTtl();
    };
    const loadTags = async () => {
      const list2 = (await dynamodb("ListTagsOfResource", { ResourceArn: t.TableArn })).Tags ?? [];
      const key = textInput({ mono: true, placeholder: "Key" });
      const value = textInput({ mono: true, placeholder: "Value" });
      tags.replaceChildren(
        list2.length ? h("table", { class: "attributes" }, h("thead", null, h("tr", null, h("th", null, "Key"), h("th", null, "Value"), h("th"))), h("tbody", null, list2.map((tag) => h("tr", null, h("td", { class: "mono" }, tag.Key), h("td", { class: "mono" }, tag.Value), h("td", null, button("Remove", () => void (async () => {
          await dynamodb("UntagResource", { ResourceArn: t.TableArn, TagKeys: [tag.Key] });
          await loadTags();
        })(), "link")))))) : h("p", { class: "muted" }, "No tags."),
        h("div", { class: "row-actions" }, key, value, button("Add tag", () => void (async () => {
          if (!key.value.trim()) return;
          await dynamodb("TagResource", { ResourceArn: t.TableArn, Tags: [{ Key: key.value.trim(), Value: value.value }] });
          await loadTags();
        })()))
      );
    };
    void loadTtl().catch((e) => ttl.replaceChildren(String(e.message)));
    void loadTags().catch((e) => tags.replaceChildren(String(e.message)));
    return h("div", null, container("Time to live (TTL)", {}, ttl), container("Tags", {}, tags));
  }
  function createPage(main) {
    const name = textInput({ mono: true, placeholder: "orders" });
    const hash = textInput({ mono: true, placeholder: "customer" });
    const hashType = select3(KEY_TYPES);
    const range = textInput({ mono: true, placeholder: "orderedAt" });
    const rangeType = select3(KEY_TYPES, "N");
    const nameField = field2("Table name", name, { constraint: NAME_RULE });
    const hashField = field2("Partition key", h("div", { class: "inline" }, hash, hashType), { hint: "Part of the primary key: items are found by it.", constraint: "1 to 255 characters, case-sensitive." });
    const rangeField = field2("Sort key", h("div", { class: "inline" }, range, rangeType), { optional: true, hint: "The second part of the key: it orders items with the same partition key, and queries can ask for a range of it." });
    const settings = radioTiles(
      "settings",
      [
        { value: "default", title: "Default settings", about: "On-demand capacity, no secondary indexes. You can change them later." },
        { value: "custom", title: "Customize settings", about: "Capacity mode, secondary indexes, time to live and tags." }
      ],
      "default"
    );
    const capacity = radioTiles(
      "capacity",
      [
        { value: "PAY_PER_REQUEST", title: "On-demand", about: "Pay per request: no capacity to plan." },
        { value: "PROVISIONED", title: "Provisioned", about: "Read and write units set in advance. Kept, not enforced here." }
      ],
      "PAY_PER_REQUEST"
    );
    const read2 = textInput({ value: "5" });
    const write = textInput({ value: "5" });
    const units = h("div", { class: "inline", hidden: true }, field2("Read units", read2).el, field2("Write units", write).el);
    capacity.onChange((v) => units.hidden = v !== "PROVISIONED");
    const indexes = [];
    const indexList = h("div", { class: "index-list" });
    const addIndex = () => {
      const form = indexForm();
      const holder = h("div", { class: "index-item" }, form.el, button("Remove", () => {
        indexes.splice(indexes.indexOf(form), 1);
        holder.remove();
      }, "link"));
      indexes.push(form);
      indexList.append(holder);
    };
    const ttl = textInput({ mono: true, placeholder: "expires" });
    const tagKey = textInput({ mono: true, placeholder: "Key" });
    const tagValue = textInput({ mono: true, placeholder: "Value" });
    const custom = h(
      "div",
      { hidden: true },
      container("Capacity mode", {}, h("div", { class: "body" }, capacity.el, units)),
      container("Secondary indexes", { info: "Optional" }, h("div", { class: "body" }, h("p", { class: "muted" }, "Query the table by other attributes. A global index has its own partition key."), indexList, iconButton("plus", "Add global index", addIndex))),
      container("Time to live (TTL)", { info: "Optional" }, h("div", { class: "body" }, field2("TTL attribute", ttl, { optional: true, hint: "A Number attribute holding when an item expires, in seconds since 1970. Expired items are deleted." }).el)),
      container("Tags", { info: "Optional" }, h("div", { class: "body" }, h("div", { class: "inline" }, tagKey, tagValue)))
    );
    settings.onChange((v) => custom.hidden = v !== "custom");
    const command = h("code", { class: "command" });
    const input = () => {
      const keys = [{ AttributeName: hash.value.trim(), KeyType: "HASH" }];
      const defs = /* @__PURE__ */ new Map([[hash.value.trim(), hashType.value]]);
      if (range.value.trim()) {
        keys.push({ AttributeName: range.value.trim(), KeyType: "RANGE" });
        defs.set(range.value.trim(), rangeType.value);
      }
      const out = { TableName: name.value.trim(), KeySchema: keys, BillingMode: "PAY_PER_REQUEST" };
      if (settings.value() === "custom") {
        out.BillingMode = capacity.value();
        if (capacity.value() === "PROVISIONED") out.ProvisionedThroughput = { ReadCapacityUnits: Number(read2.value), WriteCapacityUnits: Number(write.value) };
        const specs = indexes.map((f) => f.read()).filter((x) => typeof x !== "string");
        if (specs.length) {
          out.GlobalSecondaryIndexes = specs.map((x) => {
            defs.set(x.hash[0], x.hash[1]);
            if (x.range) defs.set(x.range[0], x.range[1]);
            const spec = indexSpec(x);
            if (out.ProvisionedThroughput) spec.ProvisionedThroughput = out.ProvisionedThroughput;
            return spec;
          });
        }
        if (tagKey.value.trim()) out.Tags = [{ Key: tagKey.value.trim(), Value: tagValue.value }];
      }
      out.AttributeDefinitions = [...defs].map(([AttributeName, AttributeType]) => ({ AttributeName, AttributeType }));
      return out;
    };
    const problems = () => {
      const out = [];
      const n = name.value.trim();
      nameField.error(n && !NAME.test(n) ? NAME_RULE : null);
      if (!NAME.test(n)) out.push("name");
      const keyOk = (k) => k.length >= 1 && k.length <= 255;
      hashField.error(hash.value && !keyOk(hash.value.trim()) ? "1 to 255 characters." : null);
      if (!keyOk(hash.value.trim())) out.push("partition key");
      rangeField.error(range.value.trim() && range.value.trim() === hash.value.trim() ? "The sort key needs a name of its own." : null);
      if (range.value.trim() && range.value.trim() === hash.value.trim()) out.push("sort key");
      if (settings.value() === "custom") {
        for (const f of indexes) if (typeof f.read() === "string") out.push("index");
        if (capacity.value() === "PROVISIONED" && !(Number(read2.value) >= 1 && Number(write.value) >= 1)) out.push("units");
      }
      return out;
    };
    const shell2 = (s2) => /^[A-Za-z0-9_./=:-]+$/.test(s2) ? s2 : `'${s2.replace(/'/g, "'\\''")}'`;
    const create = button("Create table", () => void submit(), "primary");
    const check = () => {
      const bad2 = problems();
      create.disabled = bad2.length > 0;
      const i = input();
      const parts = [
        "aws dynamodb create-table",
        `--table-name ${shell2(i.TableName || "<name>")}`,
        `--attribute-definitions ${i.AttributeDefinitions.map((d) => `AttributeName=${d.AttributeName || "<key>"},AttributeType=${d.AttributeType}`).join(" ")}`,
        `--key-schema ${i.KeySchema.map((k) => `AttributeName=${k.AttributeName || "<key>"},KeyType=${k.KeyType}`).join(" ")}`,
        i.BillingMode === "PAY_PER_REQUEST" ? "--billing-mode PAY_PER_REQUEST" : `--provisioned-throughput ReadCapacityUnits=${read2.value},WriteCapacityUnits=${write.value}`,
        i.GlobalSecondaryIndexes ? `--global-secondary-indexes ${shell2(JSON.stringify(i.GlobalSecondaryIndexes))}` : ""
      ].filter(Boolean);
      command.textContent = parts.join(" ");
    };
    const submit = async () => {
      if (problems().length) return;
      create.disabled = true;
      const i = input();
      try {
        await dynamodb("CreateTable", i);
        if (settings.value() === "custom" && ttl.value.trim()) {
          await dynamodb("UpdateTimeToLive", { TableName: i.TableName, TimeToLiveSpecification: { Enabled: true, AttributeName: ttl.value.trim() } });
        }
      } catch (e) {
        notice(e.message, "bad");
        create.disabled = false;
        return;
      }
      notice(`Created table ${i.TableName}. It's ready to use.`);
      location.hash = tablePath(i.TableName);
    };
    const page = h("div");
    page.addEventListener("input", check);
    page.addEventListener("change", check);
    page.addEventListener("click", () => setTimeout(check));
    page.replaceChildren(
      crumbs(["DynamoDB", "#/s/dynamodb"], ["Tables", "#/s/dynamodb"], ["Create table", null]),
      heading(h("span", { class: "with-tile" }, serviceTile("dynamodb", 40), "Create table"), "The table lives in the emulator, on this computer, and is ready as soon as it's created."),
      h(
        "div",
        { class: "narrow" },
        container("Table details", {}, h("div", { class: "body" }, h("p", { class: "muted" }, "A table needs a name and a primary key: a partition key, and a sort key if items share one."), nameField.el, hashField.el, rangeField.el)),
        container("Table settings", {}, h("div", { class: "body" }, settings.el)),
        custom,
        h(
          "div",
          { class: "alert info" },
          h("span", null, "The same table from a terminal: ", command, " ", button("Copy command", (e) => void copy(command.textContent ?? "", e.currentTarget), "link"))
        ),
        h("div", { class: "form-actions" }, button("Cancel", () => location.hash = "#/s/dynamodb", "link"), create)
      )
    );
    main.replaceChildren(page);
    check();
    name.focus();
    return null;
  }
  var dynamodbBrowser = {
    noun: "table",
    open: (item) => location.hash = tablePath(item.cells[0]),
    page: (main, path) => path === "+create" ? createPage(main) : tablePage(main, path),
    create: () => location.hash = "#/s/dynamodb/+create"
  };

  // requests.ts
  function statusPill(r) {
    return h("span", { class: `status ${r.status < 400 ? "ok" : "bad"}` }, r.error ? `${r.status} ${r.error}` : String(r.status));
  }
  function operation(r) {
    return r.operation || `${r.method} ${r.path}`;
  }
  function serviceTitle(name) {
    return services().find((s2) => s2.name === name)?.title ?? name;
  }
  var requestsPage = (main) => {
    const shown2 = table(
      ["Time", "Service", "Operation", "Resource", "Status", "Sent by", "Took"],
      () => state.requests.filter((r) => matches([r.service, r.operation, r.resource, r.status, r.error])).slice().reverse().map((r) => ({
        key: r.id,
        cells: [
          time(r.time),
          h("span", { class: "svc" }, r.service ? serviceTile(r.service, 22) : null, r.service ? serviceTitle(r.service) : "—"),
          operation(r),
          r.resource,
          statusPill(r),
          sender(r.user_agent),
          `${r.duration_ms} ms`
        ],
        mono: [0, 6],
        open: () => void openRequest(r)
      })),
      () => state.filter ? empty("Nothing matches the filter") : empty("No requests yet", "Point a tool at this emulator and its requests appear here as they're answered:", `AWS_ENDPOINT_URL=${location.origin} aws s3 ls`)
    );
    const box = container(
      "Requests",
      { count: state.requests.length, info: "Live", actions: [filterBox(() => shown2.update(), "Filter by service, operation, resource, status")] },
      shown2.el
    );
    main.replaceChildren(
      crumbs(["Requests", null]),
      heading("Requests", "Every request the emulator answered, newest first. Secrets in them are masked."),
      box
    );
    return () => {
      const count = box.querySelector("h2 .count");
      if (count) count.textContent = ` (${state.requests.length})`;
      shown2.update();
    };
  };
  async function openRequest(r) {
    const title = operation(r);
    openDrawer(title, h("p", { class: "muted" }, "Loading…"));
    let detail;
    try {
      detail = (await get(`requests/${r.id}`)).detail;
    } catch {
      openDrawer(title, h("p", { class: "muted" }, "That request is no longer remembered."));
      return;
    }
    const pairs = (list2) => h("dl", null, list2.map(([k, v]) => [h("dt", null, k), h("dd", { class: "mono" }, v)]));
    const facts = [
      ["Message", r.message],
      ["Service", r.service],
      ["Resource", r.resource],
      ["Region", r.region],
      ["Sent by", r.user_agent],
      ["Request ID", r.request_id],
      ["Took", `${r.duration_ms} ms`]
    ];
    openDrawer(
      title,
      statusPill(r),
      h("dl", null, facts.filter(([, v]) => v).map(([k, v]) => [h("dt", null, k), h("dd", null, v)])),
      h("h3", null, "Request"),
      h("pre", null, readable(detail.request_body) || "(no body)"),
      h("h3", null, "Response"),
      h("pre", null, readable(detail.response_body) || "(no body)"),
      h("h3", null, "Request headers"),
      pairs(detail.request_headers),
      h("h3", null, "Response headers"),
      pairs(detail.response_headers)
    );
  }

  // home.ts
  var MINUTES = 30;
  var RECENT = 6;
  function ring(share) {
    const ns = "http://www.w3.org/2000/svg";
    const svg = document.createElementNS(ns, "svg");
    svg.setAttribute("viewBox", "0 0 100 100");
    svg.setAttribute("class", "ring");
    const circle = (stroke, dash) => {
      const c = document.createElementNS(ns, "circle");
      for (const [k, v] of Object.entries({ cx: 50, cy: 50, r: 42, fill: "none", stroke, "stroke-width": 9 })) {
        c.setAttribute(k, String(v));
      }
      if (dash != null) {
        c.setAttribute("stroke-linecap", "round");
        c.setAttribute("stroke-dasharray", "264");
        c.setAttribute("stroke-dashoffset", String(264 * (1 - dash)));
        c.setAttribute("transform", "rotate(-90 50 50)");
      }
      return c;
    };
    const text = (y, size, value, cls) => {
      const t = document.createElementNS(ns, "text");
      for (const [k, v] of Object.entries({ x: 50, y, "text-anchor": "middle", "font-size": size, class: cls })) {
        t.setAttribute(k, String(v));
      }
      t.textContent = value;
      return t;
    };
    svg.append(
      circle("var(--border)"),
      circle(share == null || share >= 0.9 ? "var(--ok)" : "var(--bad)", share ?? 1),
      text(52, 20, share == null ? "—" : `${Math.round(share * 100)}%`, "big"),
      text(68, 9, share == null ? "no requests" : "succeeded", "small")
    );
    return svg;
  }
  function health(all) {
    const h0 = state.health;
    const answered = state.requests.length;
    const ok = state.requests.filter((r) => r.status < 400).length;
    const copyButton = button([icon("copy", 14), "Copy"], (e) => copy(location.origin, e.currentTarget), "link");
    return container(
      "Emulator health",
      { info: "Live" },
      h(
        "div",
        { class: "body health" },
        ring(answered ? ok / answered : null),
        h(
          "dl",
          null,
          h("dt", null, "Endpoint"),
          h("dd", { class: "mono" }, location.host, copyButton),
          h("dt", null, "Up for"),
          h("dd", null, h0 ? duration(Date.now() - h0.started) : "…"),
          h("dt", null, "Version"),
          h("dd", null, h0 ? `ferrocloud ${h0.version}` : "…"),
          h("dt", null, "Region"),
          h("dd", null, h0?.region ?? "…")
        )
      ),
      h("div", { class: "chips" }, ordered(all).map((s2) => h("span", { class: "chip ok" }, h("i"), s2.title)))
    );
  }
  function figures(all) {
    const out = [];
    for (const s2 of ordered(all)) {
      s2.listings.forEach((listing, i) => {
        if (i > 0 && !listing.items.length) return;
        out.push({
          service: s2.name,
          glyph: i === 0 ? look(s2.name).icon : "cube",
          value: listing.items.length,
          label: `${s2.title} ${listing.title.toLowerCase()}`,
          href: `#/s/${s2.name}`
        });
      });
      const items2 = s2.listings[0]?.items ?? [];
      if (s2.name === "s3" && items2.length) {
        const objects = items2.reduce((n, b) => n + (b.detail.objects ?? 0), 0);
        const size = items2.reduce((n, b) => n + (b.detail.size ?? 0), 0);
        out.push({ service: "s3", glyph: "cube", value: objects, label: `Objects · ${bytesShort(size)}`, href: "#/s/s3" });
      }
      if (s2.name === "sqs" && items2.length) {
        const waiting = items2.reduce((n, q) => n + (q.detail.counts?.visible ?? 0), 0);
        out.push({ service: "sqs", glyph: "messages", value: waiting, label: "Messages waiting", href: "#/s/sqs" });
      }
    }
    return out;
  }
  function bytesShort(n) {
    if (n < 1024) return `${n} B`;
    const units = ["KB", "MB", "GB", "TB"];
    let value = n / 1024;
    let unit = 0;
    while (value >= 1024 && unit < units.length - 1) {
      value /= 1024;
      unit += 1;
    }
    return `${value.toFixed(value < 10 ? 1 : 0)} ${units[unit]}`;
  }
  function resources(all) {
    const list2 = figures(all);
    return container(
      "Your resources",
      { info: "Everything the emulator holds" },
      list2.length ? h(
        "div",
        { class: "figures" },
        list2.map(
          (f) => h(
            "a",
            { href: f.href },
            tileOf(f.glyph, category(f.service).tile, 40),
            h("span", null, h("strong", null, f.value.toLocaleString()), h("span", { class: "link" }, f.label))
          )
        )
      ) : h("div", { class: "body muted" }, "Nothing yet. Create a bucket or a queue and it shows here.")
    );
  }
  function perMinute(requests) {
    const now = Date.now();
    const all = new Array(MINUTES).fill(0);
    const bad2 = new Array(MINUTES).fill(0);
    for (const r of requests) {
      const ago = Math.floor((now - r.time) / 6e4);
      if (ago < 0 || ago >= MINUTES) continue;
      all[MINUTES - 1 - ago] += 1;
      if (r.status >= 400) bad2[MINUTES - 1 - ago] += 1;
    }
    return { all, bad: bad2 };
  }
  function line(values, top2, close) {
    const step = 640 / (values.length - 1);
    const y = (v) => 150 - v / top2 * 130;
    const points = values.map((v, i) => `${(i * step).toFixed(1)} ${y(v).toFixed(1)}`);
    const path = `M${points.join(" L")}`;
    return close ? `${path} L640 160 L0 160 Z` : path;
  }
  function traffic() {
    const window = state.requests.filter((r) => r.time >= Date.now() - MINUTES * 6e4);
    const { all, bad: bad2 } = perMinute(window);
    const top2 = Math.max(4, ...all);
    const errors = window.filter((r) => r.status >= 400).length;
    const took = window.map((r) => r.duration_ms).sort((a, b) => a - b);
    const median = took.length ? took[Math.floor(took.length / 2)] : 0;
    const ns = "http://www.w3.org/2000/svg";
    const svg = document.createElementNS(ns, "svg");
    svg.setAttribute("viewBox", "0 0 640 160");
    svg.setAttribute("preserveAspectRatio", "none");
    svg.setAttribute("class", "chart");
    svg.innerHTML = '<defs><linearGradient id="fill" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ec7211" stop-opacity=".35"/><stop offset="1" stop-color="#ec7211" stop-opacity="0"/></linearGradient></defs><g class="grid"><line x1="0" y1="20" x2="640" y2="20"/><line x1="0" y1="85" x2="640" y2="85"/><line x1="0" y1="150" x2="640" y2="150"/></g>';
    const path = (d, cls) => {
      const p = document.createElementNS(ns, "path");
      p.setAttribute("d", d);
      p.setAttribute("class", cls);
      return p;
    };
    svg.append(path(line(all, top2, true), "area"), path(line(all, top2, false), "requests"), path(line(bad2, top2, false), "errors"));
    const kpi = (label, value, cls = "") => h("div", { class: cls }, h("span", null, label), h("strong", null, value));
    return container(
      "API traffic",
      { info: `Last ${MINUTES} minutes` },
      h(
        "div",
        { class: "body" },
        h(
          "div",
          { class: "kpis" },
          kpi("Requests", window.length.toLocaleString()),
          kpi("In the last minute", String(all[MINUTES - 1])),
          kpi("Errors", String(errors), errors ? "bad" : ""),
          kpi("Median time", `${median} ms`)
        ),
        h("div", { class: "legend" }, h("span", null, h("i", { class: "requests" }), "Requests"), h("span", null, h("i", { class: "errors" }), "Errors")),
        svg
      )
    );
  }
  function start() {
    const endpoint = location.origin;
    const ways = [
      ["s3", "Create a bucket", "Store files", "aws s3 mb s3://photos"],
      ["sqs", "Create a queue", "Send work between services", "aws sqs create-queue --queue-name jobs"],
      ["iam", "Create a role", "For your app or Terraform", "aws iam create-role --role-name app …"]
    ];
    const row = (tile, title, about, command) => h(
      "button",
      { class: "way", title: "Copy the command", onclick: (e) => copy(command, e.currentTarget) },
      tile,
      h("span", null, h("b", null, title), h("small", null, about)),
      h("code", null, command)
    );
    return container(
      "Build something",
      { info: "Click to copy" },
      h(
        "div",
        { class: "body ways" },
        ways.map(([service2, title, about, command]) => row(serviceTile(service2, 34), title, about, command)),
        row(tileOf("lock", "linear-gradient(135deg, #c8511b, #ff9900)", 34), "Connect your tools", "CLI, SDKs, Terraform", `export AWS_ENDPOINT_URL=${endpoint}`)
      )
    );
  }
  function recent(seen) {
    const latest = state.requests.slice(-RECENT).reverse();
    const rows = latest.map(
      (r) => h(
        "tr",
        { class: r.id > seen ? "new" : null, onclick: () => location.hash = "#/requests" },
        h("td", { class: "mono" }, time(r.time)),
        h("td", null, h("span", { class: "svc" }, r.service ? serviceTile(r.service, 22) : null, r.service ? services().find((s2) => s2.name === r.service)?.title ?? r.service : "—")),
        h("td", null, operation(r)),
        h("td", { class: "link" }, r.resource),
        h("td", null, statusPill(r)),
        h("td", null, sender(r.user_agent)),
        h("td", { class: "mono" }, `${r.duration_ms} ms`)
      )
    );
    return container(
      "Recent activity",
      { info: "Live", actions: [h("a", { class: "link", href: "#/requests" }, "View all requests →")] },
      latest.length ? h(
        "div",
        { class: "table" },
        h(
          "table",
          null,
          h("thead", null, h("tr", null, ["Time", "Service", "Operation", "Resource", "Status", "Sent by", "Took"].map((c) => h("th", null, c)))),
          h("tbody", null, rows)
        )
      ) : h("div", { class: "body muted" }, "Waiting for the first request. Point a tool here: ", h("code", null, `export AWS_ENDPOINT_URL=${location.origin}`))
    );
  }
  function allServices(all) {
    return container(
      "All services",
      { info: "What this emulator speaks" },
      h(
        "div",
        { class: "catalogue" },
        catalogue(all).map(
          ({ category: category2, services: list2 }) => h(
            "section",
            null,
            h("h3", null, category2),
            list2.map((s2) => {
              const held = s2.service?.listings.reduce((n, l) => n + l.items.length, 0) ?? 0;
              return h(
                "a",
                { href: s2.planned ? null : `#/s/${s2.name}`, class: s2.planned ? "soon" : null },
                serviceTile(s2.name, 36),
                h("span", null, h("b", null, s2.title), h("small", null, s2.planned ? `${look(s2.name).about} · ${s2.planned}` : look(s2.name).about)),
                held ? h("span", { class: "badge" }, held) : null
              );
            })
          )
        )
      )
    );
  }
  function createMenu() {
    const makers = Object.entries(BROWSERS).filter(([, b]) => b.create);
    if (!makers.length) return null;
    const menu = h(
      "div",
      { class: "dropdown", hidden: true },
      makers.map(
        ([name, b]) => h("button", { onclick: () => b.create?.() }, serviceTile(name, 22), `Create ${b.noun ?? "one"}`)
      )
    );
    const toggle = iconButton("plus", "Create", (e) => {
      e.stopPropagation();
      menu.hidden = !menu.hidden;
    }, "primary");
    addEventListener("click", () => menu.hidden = true, { once: true });
    return h("span", { class: "dropdown-holder" }, toggle, menu);
  }
  function reset() {
    confirmDanger({
      title: "Empty the emulator?",
      warning: "Every bucket, object, queue, message, role and request it holds is deleted. This can't be undone.",
      typeName: "empty",
      action: "Empty the emulator",
      run: async () => {
        const response = await fetch(`${API}reset`, { method: "POST" });
        if (!response.ok) throw new Error("The emulator couldn't be emptied.");
        notice("The emulator is empty.");
      }
    });
  }
  var home = (main) => {
    let seen = state.last;
    const update2 = () => {
      const all = services();
      main.replaceChildren(
        heading(
          "Console Home",
          "Your local AWS, on this computer. Nothing here leaves it, and nothing is billed.",
          iconButton("refresh", "Reset data", reset),
          createMenu()
        ),
        h(
          "div",
          { class: "grid" },
          h("div", { class: "c4" }, health(all)),
          h("div", { class: "c8" }, resources(all)),
          h("div", { class: "c7" }, traffic()),
          h("div", { class: "c5" }, start()),
          h("div", { class: "c12" }, recent(seen)),
          h("div", { class: "c12" }, allServices(all))
        )
      );
      seen = state.last;
    };
    update2();
    return update2;
  };

  // databases.ts
  var ENGINES = {
    postgres: { title: "PostgreSQL", port: 5432, image: "postgres", client: "psql" },
    mysql: { title: "MySQL", port: 3306, image: "mysql", client: "mysql" },
    mariadb: { title: "MariaDB", port: 3306, image: "mariadb", client: "mariadb" }
  };
  function databases() {
    return service("rds")?.listings.find((l) => l.title === "Databases")?.items.map((i) => i.detail) ?? [];
  }
  function database(id) {
    return databases().find((d) => d.DBInstanceIdentifier === id);
  }
  var dbPath = (id, tab = "connectivity") => `#/s/rds/databases/${encodeURIComponent(id)}/${tab}`;
  var engineText = (d) => `${ENGINES[d.Engine]?.title ?? d.Engine} ${d.EngineVersion}`;
  var endpointText = (d) => d.Endpoint ? `${d.Endpoint.Address}:${d.Endpoint.Port}` : "-";
  function statusLabel(status, note = "") {
    const kind = status === "available" ? "ok" : status === "failed" || status === "incompatible-parameters" ? "bad" : status === "stopped" ? "" : "info";
    const words = status.replace(/-/g, " ");
    return h("span", { class: `status ${kind}${kind === "info" ? " busy" : ""}`, title: note || null }, words[0].toUpperCase() + words.slice(1));
  }
  function measure(d, key) {
    const v = d.Stats?.[key];
    if (d.DBInstanceStatus !== "available" || v == null) return "-";
    if (key === "cpu") return `${Math.round(Number(v))}%`;
    if (key === "memory" || key === "size") return bytes(Number(v));
    return String(v);
  }
  async function act(run, done) {
    try {
      await run();
      notice(done);
    } catch (e) {
      notice(e.message, "bad");
    }
  }
  var stop = (id) => act(() => rds("StopDBInstance", { DBInstanceIdentifier: id }), `Stopping ${id}. Its data stays; start it again any time.`);
  var start2 = (id) => act(() => rds("StartDBInstance", { DBInstanceIdentifier: id }), `Starting ${id}`);
  var reboot = (id) => act(() => rds("RebootDBInstance", { DBInstanceIdentifier: id }), `Rebooting ${id}: a new container from its data, on the same port`);
  function takeSnapshot(id) {
    const stamp = (/* @__PURE__ */ new Date()).toISOString().slice(0, 16).replace(/[-:T]/g, "");
    const name = textInput({ mono: true, value: `${id}-${stamp}` });
    dialog({
      title: `Take a snapshot of ${id}`,
      body: [
        h("p", { class: "muted" }, "A copy of the database's data, which new databases can start from. The server pauses while it's copied."),
        field2("Snapshot name", name, { constraint: "1 to 63 letters, numbers or hyphens; starts with a letter." }).el
      ],
      action: "Take snapshot",
      confirm: async () => {
        await rds("CreateDBSnapshot", { DBInstanceIdentifier: id, DBSnapshotIdentifier: name.value.trim() });
        notice(`Taking snapshot ${name.value.trim()}`);
      }
    });
  }
  function checkbox(label, checked = false) {
    const input = h("input", { type: "checkbox", checked });
    return { el: h("label", { class: "check" }, input, h("span", null, label)), input };
  }
  function modify(d) {
    const id = String(d.DBInstanceIdentifier);
    const managed = Boolean(d.MasterUserSecret);
    const password = h("input", { class: "input mono", type: "password", autocomplete: "new-password", placeholder: "Unchanged" });
    const port = textInput({ value: String(d.Endpoint?.Port ?? ""), placeholder: "A free one" });
    const cls = textInput({ mono: true, value: String(d.DBInstanceClass ?? "") });
    const storage = textInput({ value: String(d.AllocatedStorage ?? 20) });
    const protect = checkbox("Deletion protection: it can't be deleted until this is off");
    void rds("DescribeDBInstances", { DBInstanceIdentifier: id }).then((r) => protect.input.checked = field(items(r, "DBInstances")[0], "DeletionProtection") === "true");
    dialog({
      title: `Modify ${id}`,
      body: [
        managed ? h("p", { class: "muted" }, "The master password is managed in Secrets Manager.") : field2("New master password", password, { optional: true, constraint: `At least 8 characters. Not / ' " @ or spaces.` }).el,
        field2("Port on this computer", port, { hint: "A new port recreates the container from its data." }).el,
        h("div", { class: "inline" }, field2("DB instance class", cls).el, field2("Allocated storage, GiB", storage).el),
        protect.el
      ],
      action: "Modify",
      confirm: async () => {
        const params = {
          DBInstanceIdentifier: id,
          ApplyImmediately: true,
          DeletionProtection: protect.input.checked
        };
        if (password.value) params.MasterUserPassword = password.value;
        if (port.value.trim() && port.value.trim() !== String(d.Endpoint?.Port ?? "")) params.DBPortNumber = port.value.trim();
        if (cls.value.trim() !== d.DBInstanceClass) params.DBInstanceClass = cls.value.trim();
        if (storage.value.trim() !== String(d.AllocatedStorage)) params.AllocatedStorage = storage.value.trim();
        await rds("ModifyDBInstance", params);
        notice(`Modifying ${id}`);
      }
    });
  }
  function remove(ids, after) {
    const one = ids.length === 1;
    const snapshot = checkbox("Create a final snapshot", one);
    const snapName = textInput({ mono: true, value: one ? `${ids[0]}-final` : "" });
    const snapField = field2("Final snapshot name", snapName);
    snapField.el.hidden = !one;
    snapshot.input.addEventListener("change", () => snapField.el.hidden = !snapshot.input.checked);
    const typed2 = textInput({ mono: true, placeholder: "delete me" });
    const open = dialog({
      title: one ? `Delete ${ids[0]}?` : `Delete ${ids.length} databases?`,
      body: [
        h("div", { class: "alert warn" }, h("span", null, one ? "The server and its data are deleted. A final snapshot keeps a copy." : `${ids.join(", ")}: their servers and data are deleted.`)),
        one ? [snapshot.el, snapField.el] : null,
        field2('To confirm, type "delete me" in the field.', typed2).el
      ],
      action: "Delete",
      danger: true,
      confirm: async () => {
        for (const id of ids) {
          const keep = one && snapshot.input.checked;
          await rds("DeleteDBInstance", {
            DBInstanceIdentifier: id,
            SkipFinalSnapshot: !keep,
            FinalDBSnapshotIdentifier: keep ? snapName.value.trim() : void 0
          });
        }
        notice(one ? `Deleting ${ids[0]}` : `Deleting ${ids.length} databases`);
        after?.();
      }
    });
    open.enable(false);
    typed2.addEventListener("input", () => open.enable(typed2.value === "delete me"));
  }
  function actionsOf(d, page = false) {
    if (!d) return [{ label: "Choose a database", run: () => {
    }, disabled: true }];
    const id = String(d.DBInstanceIdentifier);
    const s2 = d.DBInstanceStatus;
    const all = [
      page ? null : { label: "Connect", run: () => void (location.hash = dbPath(id)) },
      s2 === "stopped" ? { label: "Start", run: () => void start2(id) } : { label: "Stop temporarily", run: () => void stop(id), disabled: s2 !== "available" },
      { label: "Reboot", run: () => void reboot(id), disabled: s2 !== "available" },
      page ? null : { label: "Take snapshot", run: () => takeSnapshot(id), disabled: s2 !== "available" && s2 !== "stopped" },
      page ? null : { label: "Modify", run: () => modify(d), disabled: s2 !== "available" },
      { label: "Copy endpoint", run: () => void copy(endpointText(d), h("span")).then(() => notice(`Copied ${endpointText(d)}`)), disabled: !d.Endpoint },
      page ? null : { label: "Delete", run: () => remove([id]), danger: true, line: true }
    ];
    return all.filter((x) => x !== null);
  }
  var made = null;
  function databasesPage(main) {
    const rows = () => databases().filter((d) => matches([d.DBInstanceIdentifier, d.Engine, d.DBInstanceStatus]));
    let drawn = false;
    const list2 = table(
      ["DB identifier", "Status", "Engine", "Class", "Endpoint", "Connections", "CPU"],
      () => rows().map((d) => ({
        key: String(d.DBInstanceIdentifier),
        cells: [
          h("a", { href: dbPath(d.DBInstanceIdentifier), onclick: (e) => e.stopPropagation() }, d.DBInstanceIdentifier),
          statusLabel(d.DBInstanceStatus, d.Note),
          engineText(d),
          String(d.DBInstanceClass ?? ""),
          endpointText(d),
          measure(d, "connections"),
          measure(d, "cpu")
        ],
        mono: [3, 4],
        open: () => location.hash = dbPath(d.DBInstanceIdentifier)
      })),
      () => empty("No databases", "Each one is a real PostgreSQL, MySQL or MariaDB server, in a container on this computer.", "aws rds create-db-instance --engine postgres …"),
      // The table tells its choices as it's made, before the buttons are.
      { select: true, onSelect: () => drawn && renderButtons() }
    );
    const holder = h("span", { class: "actions-row" });
    const renderButtons = () => {
      const chosen = list2.selected().map(String);
      const one = chosen.length === 1 ? database(chosen[0]) : void 0;
      const del = iconButton("trash", "Delete", () => remove(chosen), "");
      del.disabled = !chosen.length;
      holder.replaceChildren(
        iconButton("refresh", "", () => list2.update()),
        actionsMenu("Actions", () => actionsOf(one)),
        del,
        iconButton("plus", "Create database", () => location.hash = "#/s/rds/databases/+create", "primary")
      );
    };
    renderButtons();
    drawn = true;
    main.replaceChildren(
      crumbs(["RDS", "#/s/rds"], ["Databases", null]),
      container(
        "Databases",
        { count: databases().length, info: "Real servers", actions: [holder] },
        h("p", { class: "muted container-note" }, "Each one is a real database server running in a container, on this computer."),
        h("div", { class: "toolbar" }, filterBox(() => list2.update(), "Find databases")),
        list2.el
      )
    );
    return () => {
      list2.update();
      const count = main.querySelector(".container .count");
      if (count) count.textContent = ` (${databases().length})`;
      const ready = made ? database(made) : void 0;
      if (ready?.DBInstanceStatus === "available" && ready.Endpoint) {
        notice(`Created database "${made}". ${engineText(ready)} is running and takes connections on ${endpointText(ready)}.`);
        made = null;
      }
    };
  }
  var CLASSES = ["db.t4g.micro", "db.t4g.small", "db.t4g.medium", "db.t4g.large", "db.m7g.large", "db.m7g.xlarge", "db.r7g.large"];
  var IDENTIFIER = /^[A-Za-z](?!.*--)[A-Za-z0-9-]{0,62}$/;
  var USER = /^[A-Za-z][A-Za-z0-9_]{0,62}$/;
  var PASSWORD = /^[!-~]{8,128}$/;
  function select4(options, chosen) {
    return h("select", { class: "input" }, options.map(([value, label]) => h("option", { value, selected: value === chosen }, label)));
  }
  var shell = (s2) => /^[A-Za-z0-9_./=:,@-]+$/.test(s2) ? s2 : `'${s2.replace(/'/g, "'\\''")}'`;
  function createPage2(main) {
    const engine = radioTiles(
      "engine",
      Object.entries(ENGINES).map(([value, e]) => ({ value, title: e.title, about: h("span", null, "The official ", h("code", null, e.image), " image") })),
      "postgres"
    );
    engine.el.classList.add("three");
    const version = select4([]);
    const imageNote = h("div", { class: "field-constraint" });
    const familyOf = /* @__PURE__ */ new Map();
    const majorOf = (v) => engine.value() === "postgres" ? v.split(".")[0] : v.split(".").slice(0, 2).join(".");
    const tagOf = (major) => engine.value() === "postgres" ? `${major}-alpine` : major;
    const loadVersions = async () => {
      const kind = engine.value();
      const [all, def] = await Promise.all([rds("DescribeDBEngineVersions", { Engine: kind }), rds("DescribeDBEngineVersions", { Engine: kind, DefaultOnly: true })]);
      const fallback = majorOf(field(items(def, "DBEngineVersions")[0], "EngineVersion"));
      const versions = items(all, "DBEngineVersions").reverse();
      version.replaceChildren(
        ...versions.map((v) => {
          const major = majorOf(field(v, "EngineVersion"));
          familyOf.set(major, field(v, "DBParameterGroupFamily"));
          return h("option", { value: major, selected: major === fallback }, `${ENGINES[kind].title} ${major}`);
        })
      );
      await loadGroups();
      check();
    };
    const identifier = textInput({ mono: true, placeholder: "app-db" });
    const idField = field2("DB instance identifier", identifier, { constraint: "1 to 63 letters, numbers or hyphens; starts with a letter. Unique in this region." });
    const user = textInput({ mono: true, value: "app" });
    const userField = field2("Master username", user, { constraint: "Letters, numbers and underscores; starts with a letter." });
    const credentials = radioTiles(
      "credentials",
      [
        { value: "managed", title: "Managed in Secrets Manager", about: h("span", null, "A random password, kept as a secret you can read with ", h("code", null, "get-secret-value"), ".") },
        { value: "self", title: "Self managed", about: "Type a password." }
      ],
      "self"
    );
    const password = h("input", { class: "input mono", type: "password", autocomplete: "new-password" });
    const passwordField = field2("Master password", password, { constraint: `At least 8 characters. Not / ' " @ or spaces.` });
    credentials.onChange((v) => passwordField.el.hidden = v === "managed");
    const dbName = textInput({ mono: true, placeholder: "app" });
    const cls = select4(CLASSES.map((c) => [c, c]), "db.t4g.micro");
    const storage = textInput({ value: "20" });
    const port = textInput({ placeholder: "A free one" });
    const portNote = h("div", { class: "field-constraint" });
    const retention = textInput({ value: "1" });
    const group = select4([["", "The default"]]);
    const loadGroups = async () => {
      const family = familyOf.get(version.value) ?? "";
      const answer = await rds("DescribeDBParameterGroups");
      const names = items(answer, "DBParameterGroups").filter((g) => field(g, "DBParameterGroupFamily") === family).map((g) => field(g, "DBParameterGroupName"));
      group.replaceChildren(...names.map((n) => h("option", { value: n.startsWith("default.") ? "" : n }, n)));
    };
    const protect = checkbox("Deletion protection: it can't be deleted until this is turned off");
    const copyTags = checkbox("Copy tags to snapshots", true);
    const tagKey = textInput({ mono: true, placeholder: "Key" });
    const tagValue = textInput({ mono: true, placeholder: "Value" });
    const more = h(
      "details",
      { class: "container more" },
      h("summary", null, h("b", null, "Additional configuration"), h("span", { class: "muted" }, " - backups, parameter group, deletion protection, tags")),
      h(
        "div",
        { class: "body" },
        field2("DB parameter group", group, { hint: "Kept with the database; its settings aren't applied to the server." }).el,
        field2("Backup retention period, days", retention, { hint: "Kept as given: snapshots you take are the backups here." }).el,
        protect.el,
        copyTags.el,
        field2("Tag", h("div", { class: "inline" }, tagKey, tagValue), { optional: true }).el
      )
    );
    const input = () => {
      const managed = credentials.value() === "managed";
      return {
        DBInstanceIdentifier: identifier.value.trim(),
        Engine: engine.value(),
        EngineVersion: version.value,
        DBInstanceClass: cls.value,
        AllocatedStorage: storage.value.trim(),
        MasterUsername: user.value.trim(),
        ManageMasterUserPassword: managed ? true : void 0,
        MasterUserPassword: managed ? void 0 : password.value,
        DBName: dbName.value.trim(),
        Port: port.value.trim(),
        DBParameterGroupName: group.value,
        BackupRetentionPeriod: retention.value.trim(),
        DeletionProtection: protect.input.checked ? true : void 0,
        CopyTagsToSnapshot: copyTags.input.checked ? true : void 0,
        "Tags.Tag.1.Key": tagKey.value.trim() || void 0,
        "Tags.Tag.1.Value": tagKey.value.trim() ? tagValue.value : void 0
      };
    };
    const problems = () => {
      const out = [];
      const id = identifier.value.trim();
      const idOk = IDENTIFIER.test(id) && !id.endsWith("-");
      idField.error(id && !idOk ? "1 to 63 letters, numbers or hyphens; starts with a letter; no two hyphens together and none at the end." : null);
      if (!idOk) out.push("identifier");
      const userOk = USER.test(user.value.trim()) && (engine.value() === "postgres" || user.value.trim().length <= 16 && user.value.trim() !== "root");
      userField.error(user.value && !userOk ? "Letters, numbers and underscores, starting with a letter (MySQL and MariaDB: up to 16, not root)." : null);
      if (!userOk) out.push("user");
      if (credentials.value() === "self") {
        const ok = PASSWORD.test(password.value) && !/[/'"@]/.test(password.value);
        passwordField.error(password.value && !ok ? `At least 8 printable characters, without / ' " @ or spaces.` : null);
        if (!ok) out.push("password");
      }
      return out;
    };
    const command = h("code", { class: "command" });
    const create = button("Create database", () => void submit(), "primary");
    const check = () => {
      create.disabled = problems().length > 0;
      const kind = engine.value();
      imageNote.replaceChildren("Runs the image ", h("code", null, `${ENGINES[kind].image}:${tagOf(version.value)}`), ": its current ", version.value, " release.");
      portNote.replaceChildren(
        "Leave it empty for a free one. Containers on the ",
        h("code", null, "ferrocloud"),
        " network reach it as ",
        h("code", null, `${identifier.value.trim() || "<identifier>"}:${ENGINES[kind].port}`),
        "."
      );
      const i = input();
      const flags = [
        ["--db-instance-identifier", i.DBInstanceIdentifier || "<identifier>"],
        ["--engine", i.Engine],
        ["--engine-version", i.EngineVersion],
        ["--db-instance-class", i.DBInstanceClass],
        ["--allocated-storage", i.AllocatedStorage],
        ["--master-username", i.MasterUsername],
        ["--master-user-password", i.MasterUserPassword ? "<password>" : void 0],
        ["--db-name", i.DBName],
        ["--port", i.Port],
        ["--db-parameter-group-name", i.DBParameterGroupName]
      ];
      command.textContent = [
        "aws rds create-db-instance",
        ...flags.filter(([, v]) => v !== void 0 && v !== "").map(([k, v]) => `${k} ${shell(String(v))}`),
        i.ManageMasterUserPassword ? "--manage-master-user-password" : "",
        i.DeletionProtection ? "--deletion-protection" : ""
      ].filter(Boolean).join(" ");
    };
    const submit = async () => {
      if (problems().length) return;
      create.disabled = true;
      const i = input();
      try {
        await rds("CreateDBInstance", i);
      } catch (e) {
        notice(e.message, "bad");
        create.disabled = false;
        return;
      }
      made = String(i.DBInstanceIdentifier).toLowerCase();
      notice(`Creating ${made}. The first time, the engine's image is downloaded.`);
      location.hash = "#/s/rds/databases";
    };
    engine.onChange(() => void loadVersions());
    version.addEventListener("change", () => void loadGroups());
    const page = h("div");
    page.addEventListener("input", check);
    page.addEventListener("change", check);
    page.addEventListener("click", () => setTimeout(check));
    page.replaceChildren(
      crumbs(["RDS", "#/s/rds"], ["Databases", "#/s/rds/databases"], ["Create database", null]),
      heading(h("span", { class: "with-tile" }, serviceTile("rds", 40), "Create database"), "A real database server starts in a container. The first time, its image is downloaded."),
      h(
        "div",
        { class: "narrow" },
        container("Engine options", {}, h("div", { class: "body" }, engine.el, field2("Engine version", version).el, imageNote)),
        container("Settings", {}, h("div", { class: "body" }, idField.el, userField.el, h("div", { class: "field" }, h("label", null, "Credentials management"), credentials.el), passwordField.el, field2("Initial database name", dbName, { optional: true }).el)),
        container(
          "Instance and storage",
          {},
          h("div", { class: "body" }, h("p", { class: "muted" }, "Kept as given and shown as on AWS; they don't limit the container."), h("div", { class: "inline" }, field2("DB instance class", cls).el, field2("Allocated storage, GiB", storage).el))
        ),
        container("Connectivity", {}, h("div", { class: "body" }, field2("Port on this computer", port).el, portNote)),
        more,
        h("div", { class: "alert info" }, h("span", null, "The same database from a terminal: ", command, " ", button("Copy command", (e) => void copy(command.textContent ?? "", e.currentTarget), "link"))),
        h("div", { class: "form-actions" }, button("Cancel", () => location.hash = "#/s/rds/databases", "link"), create)
      )
    );
    main.replaceChildren(page);
    void loadVersions().catch((e) => notice(e.message, "bad"));
    check();
    identifier.focus();
    return () => {
    };
  }

  // database.ts
  var TABS2 = [
    ["connectivity", "Connectivity"],
    ["monitoring", "Monitoring"],
    ["logs", "Logs"],
    ["configuration", "Configuration"],
    ["snapshots", "Snapshots"],
    ["tags", "Tags"]
  ];
  var secretName = (arn) => arn.split(":secret:")[1]?.replace(/-[A-Za-z0-9]{6}$/, "") ?? arn;
  function cell(label, ...value) {
    return h("div", { class: "cell" }, h("span", null, label), h("div", null, value));
  }
  function big(label, value) {
    return h("div", { class: "cell" }, h("span", null, label), h("strong", { class: "big" }, value));
  }
  function copyable(value) {
    return h("span", { class: "mono" }, value, " ", button("Copy", (e) => void copy(value, e.currentTarget), "link small"));
  }
  function summary(d) {
    const started = d.Stats?.started ? Date.parse(d.Stats.started) : NaN;
    const running = d.DBInstanceStatus === "available" && started > 0 ? `running for ${duration(Date.now() - started)}` : d.Note || "";
    return container(
      "Summary",
      {},
      h(
        "div",
        { class: "summary" },
        cell("Status", statusLabel(d.DBInstanceStatus, d.Note)),
        cell("Engine", engineText(d)),
        cell("Class", String(d.DBInstanceClass ?? "")),
        cell("Container", h("span", { class: "mono" }, d.Container), h("small", { class: "muted" }, running)),
        big("CPU", measure(d, "cpu")),
        big("Connections", measure(d, "connections")),
        big("Memory", measure(d, "memory")),
        big("Data size", measure(d, "size"))
      )
    );
  }
  function snippets(d) {
    const kind = String(d.Engine);
    const pg = kind === "postgres";
    const host = d.Endpoint?.Address ?? "localhost";
    const port = d.Endpoint?.Port ?? "<port>";
    const user = d.MasterUsername;
    const db = d.DBName ?? (pg ? "postgres" : "");
    const secret = d.MasterUserSecret ? secretName(String(d.MasterUserSecret)) : "";
    const password = secret ? `"$(aws secretsmanager get-secret-value --secret-id '${secret}' \\
    --query SecretString --output text | jq -r .password)"` : "'<your password>'";
    const env = pg ? "PGPASSWORD" : "MYSQL_PWD";
    const client = ENGINES[kind]?.client ?? "psql";
    const shellLine = pg ? `psql -h ${host} -p ${port} -U ${user} ${db}` : `${client} -h ${host} --protocol=TCP -P ${port} -u ${user} ${db}`.trim();
    const scheme = pg ? "postgresql" : kind;
    const jdbc = pg ? "postgresql" : kind;
    return [
      [client, `${env}=${password} \\
  ${shellLine}`],
      ["URL", `${scheme}://${user}:<password>@${host}:${port}/${db}`],
      [
        "Node",
        pg ? `import pg from "pg";

const client = new pg.Client({
  host: "${host}", port: ${port}, user: "${user}",
  password: process.env.DB_PASSWORD, database: "${db}",
});
await client.connect();` : `import mysql from "mysql2/promise";

const conn = await mysql.createConnection({
  host: "${host}", port: ${port}, user: "${user}",
  password: process.env.DB_PASSWORD${db ? `, database: "${db}"` : ""},
});`
      ],
      [
        "Python",
        pg ? `import os, psycopg

conn = psycopg.connect(
    host="${host}", port=${port}, user="${user}",
    password=os.environ["DB_PASSWORD"], dbname="${db}",
)` : `import os, pymysql

conn = pymysql.connect(
    host="127.0.0.1", port=${port}, user="${user}",
    password=os.environ["DB_PASSWORD"]${db ? `, database="${db}"` : ""},
)`
      ],
      ["Java", `Connection conn = DriverManager.getConnection(
    "jdbc:${jdbc}://${host}:${port}/${db}", "${user}", System.getenv("DB_PASSWORD"));`]
    ];
  }
  var way = 0;
  function connectivity(d) {
    const kind = String(d.Engine);
    const port = ENGINES[kind]?.port ?? 5432;
    const secret = d.MasterUserSecret ? String(d.MasterUserSecret) : "";
    const endpoints = container(
      "Endpoint and port",
      {},
      h(
        "div",
        { class: "summary" },
        cell("From this computer", d.Endpoint ? copyable(endpointText(d)) : h("span", { class: "muted" }, "Once the server is up")),
        cell("From containers", copyable(`${d.DBInstanceIdentifier}:${port}`), h("small", { class: "muted" }, "on the ferrocloud network")),
        cell("Master username", h("span", { class: "mono" }, d.MasterUsername)),
        cell(
          "Password",
          secret ? h("span", null, "In Secrets Manager: ", h("a", { class: "mono", href: "#/s/secretsmanager" }, secretName(secret))) : h("span", { class: "muted" }, "The one you set; it isn't shown")
        )
      )
    );
    const ways = snippets(d);
    const code = h("pre", { class: "snippet" });
    const buttons = ways.map(
      ([label], i) => h("button", { type: "button", class: i === way ? "on" : null, onclick: () => show(i) }, label)
    );
    const show = (i) => {
      way = i;
      buttons.forEach((b, j) => b.classList.toggle("on", j === i));
      code.textContent = ways[i][1];
    };
    show(Math.min(way, ways.length - 1));
    const connect = container(
      "Connect",
      { actions: [h("div", { class: "segmented" }, buttons)] },
      h(
        "div",
        { class: "body" },
        h("p", { class: "muted" }, secret ? "Ready to paste. The password is read from Secrets Manager, so it never shows here." : "Ready to paste, with your password where it says."),
        code,
        h("div", { class: "row-actions" }, iconButton("copy", "Copy", (e) => void copy(code.textContent ?? "", e.currentTarget)))
      )
    );
    return h("div", null, endpoints, connect);
  }
  function databaseMonitoring(id) {
    const dims = { DBInstanceIdentifier: id };
    const line2 = (label, metric) => ({ label, namespace: "AWS/RDS", metric, dimensions: dims, stat: "Average" });
    return monitoring(
      [
        { title: "CPU", about: "Percent of one core, average", lines: [line2("CPUUtilization", "CPUUtilization")] },
        { title: "Connections", about: "Open sessions", lines: [line2("DatabaseConnections", "DatabaseConnections")] },
        { title: "Freeable memory", about: "Bytes the container can still use", lines: [line2("FreeableMemory", "FreeableMemory")] },
        { title: "Network", about: "Bytes per second", lines: [line2("Received", "NetworkReceiveThroughput"), line2("Sent", "NetworkTransmitThroughput")] },
        { title: "Disk", about: "Bytes per second", lines: [line2("Read", "ReadThroughput"), line2("Write", "WriteThroughput")] },
        { title: "Data size", about: "On disk, bytes", lines: [line2("Data", "DatabaseSize")] }
      ],
      {
        prefix: id,
        metrics: [line2("CPUUtilization", "CPUUtilization"), line2("DatabaseConnections", "DatabaseConnections"), line2("FreeableMemory", "FreeableMemory"), line2("FreeStorageSpace", "FreeStorageSpace")],
        owns: (d) => d.DBInstanceIdentifier === id
      },
      "Measured from the running container, and kept in CloudWatch as AWS/RDS metrics every minute. Point at a graph to read its values."
    );
  }
  var LEVEL = /\b(LOG|ERROR|FATAL|PANIC|WARNING|NOTICE|INFO|DEBUG\d?|STATEMENT|DETAIL|HINT|CONTEXT):\s+|\[(Note|Warning|ERROR|System|Warn|Error)\]\s*(?:\[[^\]]*\]\s*)*/;
  function parse(raw) {
    const [stamp, ...rest] = raw.split(" ");
    let message = rest.join(" ");
    const when = Date.parse(stamp);
    const found = LEVEL.exec(message);
    let level = "";
    if (found) {
      level = (found[1] ?? found[2]).toUpperCase().replace("WARN", "WARNING").replace("WARNINGING", "WARNING");
      message = message.slice(found.index + found[0].length);
    }
    return { time: Number.isNaN(when) ? "" : new Date(when).toLocaleTimeString([], { hour12: false }), level, message };
  }
  var bad = (level) => ["ERROR", "FATAL", "PANIC"].includes(level);
  function logs(d) {
    const id = String(d.DBInstanceIdentifier);
    const file = d.Engine === "postgres" ? "error/postgresql.log" : "error/mysql-error.log";
    let lines = [];
    let raw = "";
    let errorsOnly = false;
    let loaded = 0;
    let find = "";
    const list2 = table(
      ["Time", "Level", "Message"],
      () => lines.filter((l) => (!errorsOnly || bad(l.level)) && (!find || l.message.toLowerCase().includes(find))).map((l, i) => ({
        key: i,
        cells: [l.time, h("span", { class: bad(l.level) ? "level bad" : "level" }, l.level), l.message],
        mono: [0, 2],
        open: () => {
        }
      })),
      () => empty(lines.length ? "No lines like that" : "Nothing in the log yet", lines.length ? "Try another word, or All." : "The server writes here as it starts and works.")
    );
    list2.el.classList.add("log");
    const load = async () => {
      loaded = Date.now();
      try {
        const answer = await rds("DownloadDBLogFilePortion", { DBInstanceIdentifier: id, LogFileName: file, NumberOfLines: 500 });
        raw = field(answer, "LogFileData");
        lines = raw.split("\n").map(parse).filter((l) => l.message.trim()).reverse();
      } catch (e) {
        lines = [];
        notice(e.message, "bad");
      }
      list2.update();
    };
    const all = h("button", { type: "button", class: "on", onclick: () => pick(false) }, "All");
    const errors = h("button", { type: "button", onclick: () => pick(true) }, "Errors");
    const pick = (only) => {
      errorsOnly = only;
      all.classList.toggle("on", !only);
      errors.classList.toggle("on", only);
      list2.update();
    };
    const search = h("input", {
      class: "filter",
      type: "search",
      placeholder: "Find in the log",
      oninput: (e) => {
        find = e.target.value.trim().toLowerCase();
        list2.update();
      }
    });
    const download = iconButton("download", "Download", () => {
      const link = h("a", { href: URL.createObjectURL(new Blob([raw], { type: "text/plain" })), download: `${id}-${file.split("/").pop()}` });
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 1e3);
    });
    const el = container(
      "Server log",
      { info: file, actions: [search, h("div", { class: "segmented" }, all, errors), iconButton("refresh", "", () => void load()), download] },
      h("p", { class: "muted container-note" }, "What the database server writes, from its container, newest first."),
      list2.el
    );
    void load();
    return {
      el,
      update() {
        if (Date.now() - loaded > 5e3 && el.isConnected) void load();
      }
    };
  }
  function configuration(id, d) {
    const body = h("div", { class: "body" }, "Loading…");
    void (async () => {
      try {
        const x = items(await rds("DescribeDBInstances", { DBInstanceIdentifier: id }), "DBInstances")[0];
        const group = (list2, item, name) => field(items(x, list2).find((g) => g.localName === item), name);
        const subnet = [...x.children].find((c) => c.localName === "DBSubnetGroup");
        const rows = [
          ["ARN", field(x, "DBInstanceArn"), true],
          ["Resource ID", field(x, "DbiResourceId"), true],
          ["Engine", `${ENGINES[field(x, "Engine")]?.title ?? field(x, "Engine")} ${field(x, "EngineVersion")}`],
          ["Image", String(d.Image ?? ""), true],
          ["Container", String(d.Container ?? ""), true],
          ["DB instance class", field(x, "DBInstanceClass"), true],
          ["Storage", `${field(x, "AllocatedStorage")} GiB, ${field(x, "StorageType")}${field(x, "StorageEncrypted") === "true" ? ", encrypted" : ""}`],
          ["Master username", field(x, "MasterUsername"), true],
          ["Initial database", field(x, "DBName") || "-", true],
          ["Port in the container", field(x, "DbInstancePort"), true],
          ["Parameter group", group("DBParameterGroups", "DBParameterGroup", "DBParameterGroupName"), true],
          ["Subnet group", subnet ? field(subnet, "DBSubnetGroupName") : "-", true],
          ["Availability zone", field(x, "AvailabilityZone") || "-"],
          ["Multi-AZ", field(x, "MultiAZ") === "true" ? "Yes (kept, one server here)" : "No"],
          ["Backup retention", `${field(x, "BackupRetentionPeriod")} days`],
          ["Deletion protection", field(x, "DeletionProtection") === "true" ? "On" : "Off"],
          ["Copy tags to snapshots", field(x, "CopyTagsToSnapshot") === "true" ? "Yes" : "No"],
          ["Created", new Date(field(x, "InstanceCreateTime")).toLocaleString()]
        ];
        body.replaceChildren(h("dl", { class: "details" }, rows.map(([label, value, mono]) => [h("dt", null, label), h("dd", { class: mono ? "mono" : null }, value)])));
      } catch (e) {
        body.replaceChildren(e.message);
      }
    })();
    return container("Configuration", { actions: [button("Modify", () => modify(d))] }, body);
  }
  function snapshotsTab(id) {
    const mine = () => snapshots().filter((s2) => s2.DBInstanceIdentifier === id);
    const list2 = table(
      ["Snapshot", "Status", "Engine", "Created"],
      () => mine().map((s2) => ({
        key: String(s2.DBSnapshotIdentifier),
        cells: [s2.DBSnapshotIdentifier, statusLabel(s2.Status), `${ENGINES[s2.Engine]?.title ?? s2.Engine} ${s2.EngineVersion}`, new Date(s2.SnapshotCreateTime).toLocaleString()],
        mono: [0],
        open: () => openDrawer(
          String(s2.DBSnapshotIdentifier),
          statusLabel(s2.Status),
          h("div", { class: "actions" }, iconButton("database", "Restore to a new database", () => restore(String(s2.DBSnapshotIdentifier)), "primary"))
        )
      })),
      () => empty("No snapshots", "A snapshot is a copy of the data, which new databases start from.")
    );
    return { el: container("Snapshots", { actions: [iconButton("camera", "Take snapshot", () => takeSnapshot(id))] }, list2.el), update: list2.update };
  }
  function tagsTab(arn) {
    const body = h("div", { class: "body" }, "Loading…");
    const load = async () => {
      const list2 = items(await rds("ListTagsForResource", { ResourceName: arn }), "TagList").map((t) => [field(t, "Key"), field(t, "Value")]);
      const key = textInput({ mono: true, placeholder: "Key" });
      const value = textInput({ mono: true, placeholder: "Value" });
      body.replaceChildren(
        list2.length ? h(
          "table",
          { class: "attributes" },
          h("thead", null, h("tr", null, h("th", null, "Key"), h("th", null, "Value"), h("th"))),
          h(
            "tbody",
            null,
            list2.map(
              ([k, v]) => h(
                "tr",
                null,
                h("td", { class: "mono" }, k),
                h("td", { class: "mono" }, v),
                h("td", null, button("Remove", () => void rds("RemoveTagsFromResource", { ResourceName: arn, "TagKeys.member.1": k }).then(load), "link"))
              )
            )
          )
        ) : h("p", { class: "muted" }, "No tags."),
        h(
          "div",
          { class: "row-actions" },
          key,
          value,
          button("Add tag", () => {
            if (key.value.trim()) void rds("AddTagsToResource", { ResourceName: arn, "Tags.Tag.1.Key": key.value.trim(), "Tags.Tag.1.Value": value.value }).then(load);
          })
        )
      );
    };
    void load().catch((e) => body.replaceChildren(String(e.message)));
    return container("Tags", {}, body);
  }
  function databasePage(main, id, tab) {
    const here = crumbs(["RDS", "#/s/rds"], ["Databases", "#/s/rds/databases"], [id, null]);
    const d = database(id);
    if (!d) {
      main.replaceChildren(here, heading(id, ""), container("Not here", {}, empty("There's no database by that name", state.inventory ? "It may have been deleted." : "Loading…")));
      return () => {
        if (database(id)) databasePage(main, id, tab);
      };
    }
    tab = TABS2.some(([t]) => t === tab) ? tab : "connectivity";
    const top2 = h("div", null, summary(d));
    const tabs = h("nav", { class: "tabs" }, TABS2.map(([t, label]) => h("a", { href: dbPath(id, t), class: t === tab ? "on" : null }, label)));
    let content;
    let refresh = null;
    let known = JSON.stringify([d.DBInstanceStatus, d.Endpoint, d.MasterUserSecret]);
    if (tab === "monitoring") {
      const view = databaseMonitoring(id);
      content = view.el;
      refresh = view.update;
    } else if (tab === "logs") {
      const view = logs(d);
      content = view.el;
      refresh = view.update;
    } else if (tab === "configuration") content = configuration(id, d);
    else if (tab === "snapshots") {
      const view = snapshotsTab(id);
      content = view.el;
      refresh = view.update;
    } else if (tab === "tags") content = tagsTab(String(d.DBInstanceArn));
    else content = connectivity(d);
    const buttons = h("div", { class: "actions" });
    const drawButtons = (now) => {
      const s2 = now.DBInstanceStatus;
      const snap = iconButton("camera", "Take snapshot", () => takeSnapshot(id));
      snap.disabled = s2 !== "available" && s2 !== "stopped";
      const change = button("Modify", () => modify(now), "primary");
      change.disabled = s2 !== "available";
      buttons.replaceChildren(actionsMenu("Actions", () => actionsOf(database(id), true)), snap, button("Delete", () => remove([id], () => location.hash = "#/s/rds/databases")), change);
    };
    drawButtons(d);
    main.replaceChildren(here, heading(h("span", { class: "with-tile" }, serviceTile("rds", 40), id), "", buttons), top2, tabs, content);
    return () => {
      const now = database(id);
      if (!now) return;
      top2.replaceChildren(summary(now));
      drawButtons(now);
      const next = JSON.stringify([now.DBInstanceStatus, now.Endpoint, now.MasterUserSecret]);
      if (tab === "connectivity" && next !== known) content.replaceWith(content = connectivity(now));
      known = next;
      refresh?.();
    };
  }

  // rds.ts
  function snapshots() {
    return service("rds")?.listings.find((l) => l.title === "Snapshots")?.items.map((i) => i.detail) ?? [];
  }
  function restore(snapshot) {
    const name = textInput({ mono: true, value: `${snapshot.replace(/-final$/, "")}-restored`.slice(0, 63) });
    const port = textInput({ placeholder: "A free one" });
    dialog({
      title: `Restore ${snapshot}`,
      body: [
        h("p", { class: "muted" }, "A new database starts with the snapshot's data, engine, version and master user."),
        field2("New DB instance identifier", name).el,
        field2("Port on this computer", port, { optional: true }).el
      ],
      action: "Restore",
      confirm: async () => {
        await rds("RestoreDBInstanceFromDBSnapshot", { DBSnapshotIdentifier: snapshot, DBInstanceIdentifier: name.value.trim(), Port: port.value.trim() });
        notice(`Restoring ${snapshot} to ${name.value.trim()}`);
        location.hash = dbPath(name.value.trim().toLowerCase());
      }
    });
  }
  function dashboard2(main) {
    const figures2 = h("div", { class: "figures-row six" });
    const engines = h("div", { class: "body" });
    const draw = () => {
      const all = databases();
      const by = (s2) => all.filter((d) => d.DBInstanceStatus === s2).length;
      const link = (href, label, n) => h("a", { class: "figure", href }, h("span", null, label), h("strong", null, String(n)));
      figures2.replaceChildren(
        link("#/s/rds/databases", "Databases", all.length),
        link("#/s/rds/databases", "Available", by("available")),
        link("#/s/rds/databases", "Stopped", by("stopped")),
        link("#/s/rds/snapshots", "Snapshots", snapshots().length),
        link("#/s/rds/databases", "Starting or changing", all.filter((d) => !["available", "stopped", "failed"].includes(d.DBInstanceStatus)).length),
        link("#/s/rds/databases", "Failed", by("failed"))
      );
      engines.replaceChildren(
        all.length ? h(
          "ul",
          { class: "plain" },
          Object.entries(ENGINES).map(([kind, e]) => {
            const n = all.filter((d) => d.Engine === kind).length;
            return n ? h("li", null, h("b", null, e.title), `: ${n}`) : null;
          })
        ) : empty("No databases yet", "Create one here, or with the CLI, an SDK or Terraform.", "aws rds create-db-instance --engine postgres …")
      );
    };
    draw();
    main.replaceChildren(
      crumbs(["RDS", "#/s/rds"], ["Dashboard", null]),
      heading(
        h("span", { class: "with-tile" }, serviceTile("rds", 40), "Dashboard"),
        "Real PostgreSQL, MySQL and MariaDB servers, each in its own container on this computer, behind RDS's API.",
        iconButton("plus", "Create database", () => location.hash = "#/s/rds/databases/+create", "primary")
      ),
      container("Resources", {}, h("div", { class: "body" }, figures2)),
      container("By engine", {}, engines),
      container(
        "Good to know",
        {},
        h(
          "ul",
          { class: "body plain notes" },
          h("li", null, "ferrocloud starts the servers through the container engine (Docker, Podman…). In a container, mount its socket: ", h("code", null, "-v /var/run/docker.sock:/var/run/docker.sock"), "."),
          h("li", null, "Each database is published on a port of this computer, and named by its identifier on the ", h("code", null, "ferrocloud"), " network for other containers."),
          h("li", null, "Data lives in a volume per database: it outlives restarts, and goes with the database or a reset.")
        )
      )
    );
    return draw;
  }
  function snapshotsPage(main) {
    let drawn = false;
    const list2 = table(
      ["Snapshot", "Database", "Status", "Engine", "Created"],
      () => snapshots().filter((s2) => matches([s2.DBSnapshotIdentifier, s2.DBInstanceIdentifier])).map((s2) => ({
        key: String(s2.DBSnapshotIdentifier),
        cells: [
          s2.DBSnapshotIdentifier,
          h("a", { href: dbPath(s2.DBInstanceIdentifier), onclick: (e) => e.stopPropagation() }, s2.DBInstanceIdentifier),
          statusLabel(s2.Status),
          `${ENGINES[s2.Engine]?.title ?? s2.Engine} ${s2.EngineVersion}`,
          new Date(s2.SnapshotCreateTime).toLocaleString()
        ],
        mono: [0],
        open: () => openDrawer(
          String(s2.DBSnapshotIdentifier),
          statusLabel(s2.Status),
          h("pre", null, JSON.stringify(s2, null, 2)),
          h("div", { class: "actions" }, iconButton("database", "Restore", () => restore(String(s2.DBSnapshotIdentifier)), "primary"))
        )
      })),
      () => empty("No snapshots", "Take one from a database's page, or with create-db-snapshot.", "aws rds create-db-snapshot --db-instance-identifier app-db --db-snapshot-identifier app-db-1"),
      { select: true, onSelect: () => drawn && draw() }
    );
    const holder = h("span", { class: "actions-row" });
    const draw = () => {
      const chosen = list2.selected().map(String);
      const restoreButton = button("Restore", () => restore(chosen[0]));
      restoreButton.disabled = chosen.length !== 1;
      const del = iconButton(
        "trash",
        "Delete",
        () => confirmDanger({
          title: chosen.length === 1 ? `Delete snapshot ${chosen[0]}?` : `Delete ${chosen.length} snapshots?`,
          warning: "The copies of the data are deleted. Databases made from them stay.",
          typeName: chosen.length === 1 ? chosen[0] : "delete",
          action: "Delete",
          run: async () => {
            for (const id of chosen) await rds("DeleteDBSnapshot", { DBSnapshotIdentifier: id });
            notice(chosen.length === 1 ? `Deleted snapshot ${chosen[0]}` : `Deleted ${chosen.length} snapshots`);
          }
        })
      );
      del.disabled = !chosen.length;
      holder.replaceChildren(restoreButton, del);
    };
    draw();
    drawn = true;
    main.replaceChildren(
      crumbs(["RDS", "#/s/rds"], ["Snapshots", null]),
      container("Manual snapshots", { count: snapshots().length, actions: [holder] }, h("div", { class: "toolbar" }, filterBox(() => list2.update(), "Find snapshots")), list2.el)
    );
    return () => {
      list2.update();
      const count = main.querySelector(".container .count");
      if (count) count.textContent = ` (${snapshots().length})`;
    };
  }
  function subnetGroupsPage(main) {
    let groups = [];
    const list2 = table(
      ["Name", "Description", "VPC", "Subnets"],
      () => groups.map((g) => {
        const name = field(g, "DBSubnetGroupName");
        const subnets = items(g, "Subnets").map((s2) => field(s2, "SubnetIdentifier"));
        return {
          key: name,
          cells: [name, field(g, "DBSubnetGroupDescription"), field(g, "VpcId"), subnets.join(", ")],
          mono: [0, 2, 3],
          open: () => openDrawer(
            name,
            h("dl", null, h("dt", null, "ARN"), h("dd", { class: "mono" }, field(g, "DBSubnetGroupArn")), h("dt", null, "Subnets"), h("dd", { class: "mono" }, subnets.join(", "))),
            h(
              "div",
              { class: "actions" },
              iconButton("trash", "Delete", () => confirmDanger({
                title: `Delete subnet group ${name}?`,
                warning: "Databases that name it keep running.",
                typeName: name,
                action: "Delete",
                run: async () => {
                  await rds("DeleteDBSubnetGroup", { DBSubnetGroupName: name });
                  notice(`Deleted subnet group ${name}`);
                  void load();
                }
              }), "danger")
            )
          )
        };
      }),
      () => empty("No subnet groups", "Kept as given, for what Terraform and CloudFormation set up: databases here are reached on this computer.")
    );
    const load = async () => {
      groups = items(await rds("DescribeDBSubnetGroups"), "DBSubnetGroups");
      list2.update();
      const count = main.querySelector(".container .count");
      if (count) count.textContent = ` (${groups.length})`;
    };
    const create = () => {
      const name = textInput({ mono: true, placeholder: "private" });
      const about = textInput({ value: "Private subnets" });
      const subnets = textInput({ mono: true, placeholder: "subnet-0a1b, subnet-2c3d" });
      dialog({
        title: "Create subnet group",
        body: [field2("Name", name).el, field2("Description", about).el, field2("Subnet IDs", subnets, { hint: "Kept as given, separated by commas." }).el],
        action: "Create",
        confirm: async () => {
          const params = { DBSubnetGroupName: name.value.trim(), DBSubnetGroupDescription: about.value };
          subnets.value.split(/[\s,]+/).filter(Boolean).forEach((s2, i) => params[`SubnetIds.SubnetIdentifier.${i + 1}`] = s2);
          await rds("CreateDBSubnetGroup", params);
          notice(`Created subnet group ${name.value.trim()}`);
          void load();
        }
      });
    };
    main.replaceChildren(crumbs(["RDS", "#/s/rds"], ["Subnet groups", null]), container("Subnet groups", { count: 0, info: "Kept", actions: [iconButton("plus", "Create subnet group", create, "primary")] }, list2.el));
    void load().catch((e) => notice(e.message, "bad"));
    return () => {
    };
  }
  function parameterGroupsPage(main) {
    let groups = [];
    const list2 = table(
      ["Name", "Family", "Description"],
      () => groups.map((g) => {
        const name = field(g, "DBParameterGroupName");
        return { key: name, cells: [name, field(g, "DBParameterGroupFamily"), field(g, "Description")], mono: [0, 1], open: () => void openGroup(name) };
      }),
      () => empty("No parameter groups")
    );
    const load = async () => {
      groups = items(await rds("DescribeDBParameterGroups"), "DBParameterGroups");
      list2.update();
      const count = main.querySelector(".container .count");
      if (count) count.textContent = ` (${groups.length})`;
    };
    const openGroup = async (name) => {
      const own2 = name.startsWith("default.");
      const params = items(await rds("DescribeDBParameters", { DBParameterGroupName: name, Source: "user" }), "Parameters");
      const key = textInput({ mono: true, placeholder: "work_mem" });
      const value = textInput({ mono: true, placeholder: "8192" });
      openDrawer(
        name,
        h("p", { class: "muted" }, "Kept with the group and given back; the servers here run with their engine's own settings."),
        params.length ? h("dl", null, params.map((p) => [h("dt", { class: "mono" }, field(p, "ParameterName")), h("dd", { class: "mono" }, field(p, "ParameterValue"))])) : h("p", { class: "muted" }, "No parameters set."),
        own2 ? h("p", { class: "muted" }, "A default group can't be changed.") : h(
          "div",
          null,
          h("div", { class: "row-actions" }, key, value, button("Set", () => void (async () => {
            await rds("ModifyDBParameterGroup", {
              DBParameterGroupName: name,
              "Parameters.Parameter.1.ParameterName": key.value.trim(),
              "Parameters.Parameter.1.ParameterValue": value.value,
              "Parameters.Parameter.1.ApplyMethod": "immediate"
            });
            void openGroup(name);
          })().catch((e) => notice(e.message, "bad")))),
          h(
            "div",
            { class: "actions" },
            iconButton("trash", "Delete group", () => confirmDanger({
              title: `Delete parameter group ${name}?`,
              warning: "Its parameters are deleted.",
              typeName: name,
              action: "Delete",
              run: async () => {
                await rds("DeleteDBParameterGroup", { DBParameterGroupName: name });
                notice(`Deleted parameter group ${name}`);
                void load();
              }
            }), "danger")
          )
        )
      );
    };
    const create = async () => {
      const answer = await rds("DescribeDBEngineVersions");
      const families = [...new Set(items(answer, "DBEngineVersions").map((v) => field(v, "DBParameterGroupFamily")))];
      const name = textInput({ mono: true, placeholder: "tuned" });
      const family = h("select", { class: "input" }, families.map((f) => h("option", { value: f }, f)));
      const about = textInput({ value: "My settings" });
      dialog({
        title: "Create parameter group",
        body: [field2("Name", name).el, field2("Family", family).el, field2("Description", about).el],
        action: "Create",
        confirm: async () => {
          await rds("CreateDBParameterGroup", { DBParameterGroupName: name.value.trim(), DBParameterGroupFamily: family.value, Description: about.value });
          notice(`Created parameter group ${name.value.trim()}`);
          void load();
        }
      });
    };
    main.replaceChildren(
      crumbs(["RDS", "#/s/rds"], ["Parameter groups", null]),
      container("Parameter groups", { count: 0, info: "Kept", actions: [iconButton("plus", "Create parameter group", () => void create(), "primary")] }, list2.el)
    );
    void load().catch((e) => notice(e.message, "bad"));
    return () => {
    };
  }
  var rdsBrowser = {
    noun: "database",
    nav: [
      { label: "Dashboard", path: "" },
      { label: "Databases", path: "databases", listing: "Databases" },
      { label: "Snapshots", path: "snapshots", listing: "Snapshots" },
      { label: "Subnet groups", path: "subnet-groups" },
      { label: "Parameter groups", path: "parameter-groups" }
    ],
    create: () => location.hash = "#/s/rds/databases/+create",
    page: (main, path) => {
      const [page, ...rest] = path.split("/");
      if (page === "databases") {
        const [id, tab] = rest.map(decodeURIComponent);
        if (id === "+create") return createPage2(main);
        return id ? databasePage(main, id, tab ?? "") : databasesPage(main);
      }
      if (page === "snapshots") return snapshotsPage(main);
      if (page === "subnet-groups") return subnetGroupsPage(main);
      if (page === "parameter-groups") return parameterGroupsPage(main);
      if (page) {
        const name = decodeURIComponent(page);
        if (snapshots().some((s2) => s2.DBSnapshotIdentifier === name)) return snapshotsPage(main);
        return databasePage(main, name, rest[0] ?? "");
      }
      return dashboard2(main);
    }
  };

  // s3.ts
  var PAGE2 = 1e3;
  function keyPath(key) {
    return key.split("/").map(encodeURIComponent).join("/");
  }
  function objectUrl(bucket, key) {
    return `/${encodeURIComponent(bucket)}/${keyPath(key)}`;
  }
  function folderHref(bucket, prefix) {
    return `#/s/s3/${encodeURIComponent(bucket)}/${keyPath(prefix)}`;
  }
  async function s3(method, path, body, headers) {
    const response = await fetch(path, { method, body, headers, cache: "no-store" });
    if (!response.ok) {
      const text = await response.text();
      const message = /<Message>([^<]*)<\/Message>/.exec(text);
      throw new Error(message ? message[1] : `${method} ${path}: ${response.status}`);
    }
    return response;
  }
  async function listFolder(bucket, prefix, token) {
    const query2 = new URLSearchParams({ "list-type": "2", delimiter: "/", prefix, "max-keys": String(PAGE2) });
    if (token) query2.set("continuation-token", token);
    const response = await s3("GET", `/${encodeURIComponent(bucket)}?${query2}`);
    const doc = new DOMParser().parseFromString(await response.text(), "application/xml");
    const text = (el, tag) => el.getElementsByTagName(tag)[0]?.textContent ?? "";
    return {
      folders: [...doc.getElementsByTagName("CommonPrefixes")].map((el) => text(el, "Prefix")),
      objects: [...doc.getElementsByTagName("Contents")].map(
        (el) => ({
          key: text(el, "Key"),
          size: Number(text(el, "Size")),
          modified: text(el, "LastModified"),
          etag: text(el, "ETag")
        })
      ),
      next: text(doc, "IsTruncated") === "true" ? text(doc, "NextContinuationToken") : null
    };
  }
  async function openObject(bucket, object, reload) {
    const url = objectUrl(bucket, object.key);
    const name = object.key.split("/").pop() ?? object.key;
    const facts = (type) => {
      const rows = [
        ["Key", object.key, false],
        ["Size", `${bytes(object.size)} (${object.size.toLocaleString()} bytes)`, false],
        ["Modified", object.modified, false],
        ["ETag", object.etag, true],
        ["Type", type, false],
        ["URL", location.origin + url, true]
      ];
      return h("dl", null, rows.filter(([, v]) => v).map(([k, v, mono]) => [h("dt", null, k), h("dd", { class: mono ? "mono" : null }, v)]));
    };
    const remove2 = () => confirmDanger({
      title: `Delete ${name}?`,
      warning: `The object ${object.key} (${bytes(object.size)}) is deleted. This can't be undone.`,
      action: "Delete object",
      run: async () => {
        await s3("DELETE", url);
        closeDrawer();
        notice(`Deleted ${object.key}`);
        reload();
      }
    });
    const actions = h(
      "div",
      { class: "actions" },
      h("a", { class: "button primary", href: url, download: name }, icon("download", 16), "Download"),
      button([icon("trash", 16), "Delete"], remove2, "danger")
    );
    openDrawer(name, facts(""), actions);
    try {
      const head = await s3("HEAD", url);
      if (!$("drawer").hidden) openDrawer(name, facts(head.headers.get("content-type") ?? ""), actions);
    } catch {
    }
  }
  function dropZone(main, upload) {
    const overlay = h("div", { class: "drop", hidden: true }, h("div", null, icon("upload", 34), "Drop to upload here"));
    let depth = 0;
    const hasFiles = (e) => Boolean(e.dataTransfer && [...e.dataTransfer.types].includes("Files"));
    main.ondragenter = (e) => {
      if (!hasFiles(e)) return;
      depth += 1;
      overlay.hidden = false;
    };
    main.ondragleave = () => {
      depth = Math.max(0, depth - 1);
      if (!depth) overlay.hidden = true;
    };
    main.ondragover = (e) => {
      if (hasFiles(e)) e.preventDefault();
    };
    main.ondrop = (e) => {
      e.preventDefault();
      depth = 0;
      overlay.hidden = true;
      if (e.dataTransfer?.files.length) upload([...e.dataTransfer.files]);
    };
    return overlay;
  }
  function usage(bucket) {
    const row = service("s3")?.listings[0]?.items.find((i) => i.cells[0] === bucket);
    return row ? `${row.cells[1]}/${row.detail.size}` : "";
  }
  function bucketPage(main, path) {
    const [bucketPart, ...rest] = path.split("/");
    const bucket = decodeURIComponent(bucketPart);
    const prefix = rest.map(decodeURIComponent).join("/");
    let folders = [];
    let objects = [];
    let next = null;
    let problem = "";
    const status = h("span");
    const shown2 = table(
      ["Name", "Size", "Last modified"],
      () => [
        ...folders.filter((f) => matches([f])).map((f) => ({
          key: f,
          cells: [h("span", { class: "name-cell folder" }, icon("folder", 17), f.slice(prefix.length)), "—", ""],
          open: () => location.hash = folderHref(bucket, f)
        })),
        ...objects.filter((o) => matches([o.key])).map((o) => ({
          key: o.key,
          cells: [h("span", { class: "name-cell" }, icon("file", 17), o.key.slice(prefix.length)), bytes(o.size), o.modified],
          mono: [2],
          open: () => void openObject(bucket, o, () => void load(false))
        }))
      ],
      () => problem ? empty(problem) : empty("This folder is empty", "Drop files here, click Upload, or copy one in:", `aws s3 cp ./file.txt s3://${bucket}/${prefix}`)
    );
    const more = button("Show more", () => void load(true));
    more.hidden = true;
    async function load(append2) {
      try {
        const page = await listFolder(bucket, prefix, append2 ? next : null);
        folders = append2 ? folders.concat(page.folders) : page.folders;
        objects = append2 ? objects.concat(page.objects) : page.objects;
        next = page.next;
        problem = "";
      } catch (e) {
        folders = [];
        objects = [];
        next = null;
        problem = e.message;
      }
      more.hidden = !next;
      const parts2 = [folders.length && plural(folders.length, "folder"), plural(objects.length, "object")].filter(Boolean);
      status.textContent = problem ? "" : `${parts2.join(" · ")}${next ? " so far" : ""}`;
      shown2.update();
    }
    async function upload(files) {
      for (const [i, file] of files.entries()) {
        status.textContent = `Uploading ${file.name} (${i + 1} of ${files.length})…`;
        try {
          await s3("PUT", objectUrl(bucket, prefix + file.name), file, file.type ? { "content-type": file.type } : {});
        } catch (e) {
          notice(`${file.name}: ${e.message}`, "bad");
        }
      }
      notice(`Uploaded ${plural(files.length, "file")}`);
      void load(false);
    }
    const picker = h("input", {
      type: "file",
      multiple: true,
      hidden: true,
      onchange: (e) => {
        const input = e.target;
        const files = [...input.files ?? []];
        input.value = "";
        void upload(files);
      }
    });
    const parts = prefix.split("/").filter(Boolean);
    main.replaceChildren(
      dropZone(main, (files) => void upload(files)),
      crumbs(
        ["S3", "#/s/s3"],
        ["Buckets", "#/s/s3"],
        [bucket, parts.length ? folderHref(bucket, "") : null],
        ...parts.map((part, i) => [part, i < parts.length - 1 ? folderHref(bucket, parts.slice(0, i + 1).join("/") + "/") : null])
      ),
      heading(h("span", { class: "with-tile" }, serviceTile("s3", 40), parts.length ? parts[parts.length - 1] : bucket), status),
      container(
        "Objects",
        {
          info: "Drop files anywhere to upload",
          actions: [filterBox(() => shown2.update(), "Find objects by prefix"), iconButton("upload", "Upload", () => picker.click(), "primary"), picker]
        },
        shown2.el,
        more
      )
    );
    void load(false);
    let seen = usage(bucket);
    return () => {
      const now = usage(bucket);
      if (now !== seen) {
        seen = now;
        void load(false);
      }
    };
  }
  function bucketNameProblem(name) {
    if (name.length < 3 || name.length > 63) return "Bucket names are 3 to 63 characters long.";
    if (!/^[a-z0-9.-]+$/.test(name)) return "Bucket names can use only lowercase letters, numbers, dots (.) and hyphens (-).";
    if (!/^[a-z0-9].*[a-z0-9]$/.test(name)) return "Bucket names start and end with a letter or a number.";
    if (name.includes("..")) return "Bucket names can't have two dots in a row.";
    if (/^\d+\.\d+\.\d+\.\d+$/.test(name)) return "Bucket names can't look like an IP address.";
    return null;
  }
  function newBucket() {
    const name = textInput({ placeholder: "my-bucket", mono: true });
    const nameField = field2("Bucket name", name, {
      constraint: "3 to 63 characters: lowercase letters, numbers, dots (.) and hyphens (-), starting and ending with a letter or number."
    });
    const open = dialog({
      title: "Create bucket",
      body: [nameField.el],
      action: "Create bucket",
      confirm: async () => {
        const bucket = name.value.trim();
        await s3("PUT", `/${encodeURIComponent(bucket)}`);
        notice(`Created bucket ${bucket}`);
        location.hash = `#/s/s3/${encodeURIComponent(bucket)}/`;
      }
    });
    open.enable(false);
    name.addEventListener("input", () => {
      const problem = name.value ? bucketNameProblem(name.value.trim()) : null;
      nameField.error(problem);
      open.enable(Boolean(name.value) && !problem);
    });
  }
  var s3Browser = {
    noun: "bucket",
    open: (item) => location.hash = `#/s/s3/${encodeURIComponent(item.cells[0])}/`,
    page: bucketPage,
    create: newBucket
  };

  // service.ts
  var servicePage = (main, name) => {
    const s2 = service(name);
    if (!s2) {
      main.replaceChildren(heading(name, state.inventory ? "No such service here." : "Loading…"));
      return null;
    }
    const browser = BROWSERS[name];
    const title = h("span", { class: "with-tile" }, serviceTile(name, 40), s2.title);
    if (s2.error) {
      main.replaceChildren(heading(title, h("span", { class: "bad" }, s2.error)));
      return null;
    }
    if (!s2.listings.length) {
      main.replaceChildren(
        crumbs([s2.title, null]),
        heading(title, look(name).about),
        container(
          "Nothing to list",
          {},
          empty(
            `${s2.title} keeps nothing`,
            "Each request is answered on its own. Tools call it behind the scenes; try it yourself:",
            name === "sts" ? "aws sts get-caller-identity" : `aws ${name} help`
          )
        )
      );
      return null;
    }
    const listing = () => {
      const current2 = service(name) ?? s2;
      return current2.listings[Math.min(state.tab[name] ?? 0, current2.listings.length - 1)];
    };
    const shown2 = table(
      listing().columns,
      () => filtered(listing().items).map((item) => ({
        key: item.cells[0],
        cells: item.cells,
        mono: [listing().columns.indexOf("ARN")],
        open: () => browser?.open ? browser.open(item) : openDrawer(item.cells[0], h("h3", null, "Record"), h("pre", null, JSON.stringify(expanded(item.detail), null, 2)))
      })),
      () => state.filter ? empty("Nothing matches the filter") : empty(`No ${listing().title.toLowerCase()} yet`, "Create one with the AWS CLI, an SDK or Terraform, and it shows up here.")
    );
    const create = browser?.create ? iconButton("plus", `Create ${browser.noun ?? "one"}`, () => browser.create?.(), "primary") : null;
    main.replaceChildren(
      crumbs([s2.title, `#/s/${name}`], [listing().title, null]),
      heading(title, look(name).about),
      container(
        listing().title,
        { count: listing().items.length, actions: [filterBox(() => shown2.update()), create] },
        shown2.el
      )
    );
    return () => {
      if (!service(name)) return;
      const header = main.querySelector(".container h2 .count");
      if (header) header.textContent = ` (${listing().items.length})`;
      shown2.update();
    };
  };

  // sqs.ts
  async function sqs(operation2, input) {
    const response = await fetch("/", {
      method: "POST",
      headers: { "x-amz-target": `AmazonSQS.${operation2}`, "content-type": "application/x-amz-json-1.0" },
      body: JSON.stringify(input)
    });
    const answer = await response.json().catch(() => ({}));
    if (!response.ok) throw new Error(String(answer.message ?? `${operation2}: ${response.status}`));
    return answer;
  }
  function queueUrl(name) {
    return `${location.origin}/${state.health?.account ?? "000000000000"}/${name}`;
  }
  function queueItem(name) {
    return service("sqs")?.listings[0]?.items.find((i) => i.cells[0] === name);
  }
  function counts(name) {
    return JSON.stringify(queueItem(name)?.detail.counts ?? null);
  }
  function stateLabel2(s2) {
    return h("span", { class: `status ${s2 === "available" ? "ok" : s2 === "in flight" ? "warn" : "info"}` }, s2);
  }
  function openMessage(m) {
    let body = m.body;
    try {
      body = JSON.stringify(JSON.parse(m.body), null, 2);
    } catch {
    }
    const attributes = Object.entries(m.attributes ?? {});
    openDrawer(
      "Message",
      stateLabel2(m.state),
      h(
        "dl",
        null,
        h("dt", null, "ID"),
        h("dd", { class: "mono" }, m.id),
        h("dt", null, "Sent"),
        h("dd", null, m.sent),
        h("dt", null, "Received"),
        h("dd", null, `${m.receives} times`),
        m.group ? [h("dt", null, "Group"), h("dd", null, m.group)] : null
      ),
      h("h3", null, "Body"),
      h("pre", null, body),
      attributes.length ? [
        h("h3", null, "Attributes"),
        h("dl", null, attributes.map(([k, v]) => [h("dt", null, k), h("dd", null, `${v.StringValue ?? v.BinaryValue ?? ""} `, h("small", { class: "muted" }, v.DataType))]))
      ] : null
    );
  }
  function figure2(label, value, tone = "") {
    return h("div", { class: `figure ${tone}` }, h("span", null, label), h("strong", null, value));
  }
  function queuePage(main, path) {
    const name = decodeURIComponent(path.split("/")[0]);
    const url = queueUrl(name);
    let messages = [];
    let problem = "";
    const details = h("div");
    const drawDetails = () => {
      const item = queueItem(name);
      if (!item) {
        details.replaceChildren(empty("This queue isn't here", "It may have been deleted."));
        return;
      }
      const d = item.detail;
      const settings = d.settings ?? {};
      const copyUrl = button([icon("copy", 14), "Copy"], (e) => void copy(url, e.currentTarget), "link");
      const redrive = settings.redrive ? `${settings.redrive.target}, after ${settings.redrive.max_receives} receives` : "None";
      details.replaceChildren(
        h(
          "div",
          { class: "figures-row" },
          figure2("Available", String(d.counts?.visible ?? 0), "ok"),
          figure2("In flight", String(d.counts?.in_flight ?? 0), "warn"),
          figure2("Delayed", String(d.counts?.delayed ?? 0), "info")
        ),
        h(
          "dl",
          { class: "details" },
          h("dt", null, "Type"),
          h("dd", null, d.fifo ? "FIFO" : "Standard"),
          h("dt", null, "URL"),
          h("dd", { class: "mono" }, url, copyUrl),
          h("dt", null, "Visibility timeout"),
          h("dd", null, `${settings.visibility_timeout ?? 30} s`),
          h("dt", null, "Delivery delay"),
          h("dd", null, `${settings.delay ?? 0} s`),
          h("dt", null, "Retention"),
          h("dd", null, `${Math.round((settings.retention ?? 345600) / 86400)} days`),
          h("dt", null, "Dead-letter queue"),
          h("dd", null, redrive),
          h("dt", null, "Created"),
          h("dd", null, d.created ?? "")
        )
      );
    };
    const list2 = table(
      ["Sent", "Body", "Group", "Received", "State"],
      () => messages.map((m) => ({
        key: m.id,
        cells: [time(Date.parse(m.sent)), m.body.length > 80 ? `${m.body.slice(0, 80)}…` : m.body, m.group ?? "", String(m.receives), stateLabel2(m.state)],
        mono: [0, 1],
        open: () => openMessage(m)
      })),
      () => problem ? empty(problem) : empty("No messages", "Send one above, or from your code:", `aws sqs send-message --queue-url ${url} --message-body hello`)
    );
    async function load() {
      try {
        messages = (await get(`browse/sqs/${encodeURIComponent(name)}/messages`)).messages;
        problem = "";
      } catch (e) {
        messages = [];
        problem = e.message;
      }
      drawDetails();
      list2.update();
    }
    const fifo = name.endsWith(".fifo");
    const body = h("textarea", { class: "input", rows: 4, placeholder: '{"order": 7}' });
    const group = h("input", { class: "input", placeholder: "Message group ID", value: "default" });
    const send = async () => {
      if (!body.value.trim()) return;
      try {
        const input = { QueueUrl: url, MessageBody: body.value };
        if (fifo) {
          input.MessageGroupId = group.value || "default";
          input.MessageDeduplicationId = `${Date.now()}`;
        }
        await sqs("SendMessage", input);
        body.value = "";
        notice("Message sent");
        void load();
      } catch (e) {
        notice(e.message, "bad");
      }
    };
    const purge = () => confirmDanger({
      title: `Purge ${name}?`,
      warning: "Every message in the queue is deleted, those in flight and delayed too. This can't be undone.",
      typeName: "purge",
      action: "Purge",
      run: async () => {
        await sqs("PurgeQueue", { QueueUrl: url });
        notice(`Purged ${name}`);
        void load();
      }
    });
    const remove2 = () => confirmDanger({
      title: `Delete queue ${name}?`,
      warning: "The queue and every message in it are deleted. This can't be undone.",
      typeName: name,
      action: "Delete queue",
      run: async () => {
        await sqs("DeleteQueue", { QueueUrl: url });
        notice(`Deleted ${name}`);
        location.hash = "#/s/sqs";
      }
    });
    main.replaceChildren(
      crumbs(["SQS", "#/s/sqs"], ["Queues", "#/s/sqs"], [name, null]),
      heading(
        h("span", { class: "with-tile" }, serviceTile("sqs", 40), name),
        fifo ? "FIFO queue" : "Standard queue",
        iconButton("trash", "Purge", purge),
        iconButton("trash", "Delete", remove2, "danger")
      ),
      h(
        "div",
        { class: "grid" },
        h("div", { class: "c7" }, container("Details", { info: "Live" }, h("div", { class: "body" }, details))),
        h(
          "div",
          { class: "c5" },
          container(
            "Send a message",
            {},
            h(
              "div",
              { class: "body form" },
              h("label", null, "Body", body),
              fifo ? h("label", null, "Group", group) : null,
              iconButton("send", "Send message", () => void send(), "primary")
            )
          )
        ),
        h(
          "div",
          { class: "c12" },
          container(
            "Messages",
            { info: "Looked at, not received", actions: [iconButton("refresh", "Refresh", () => void load())] },
            list2.el
          )
        )
      )
    );
    void load();
    let seen = counts(name);
    return () => {
      const now = counts(name);
      if (now !== seen) {
        seen = now;
        void load();
      }
    };
  }
  function queueNameProblem(name, fifo) {
    const base = fifo ? name.replace(/\.fifo$/, "") : name;
    if (!base || name.length > 80) return "A queue name has 1 to 80 characters.";
    if (!/^[A-Za-z0-9_-]+$/.test(base)) return "A queue name can use only letters, numbers, hyphens (-) and underscores (_).";
    return null;
  }
  function newQueue() {
    const type = radioTiles(
      "queue-type",
      [
        { value: "standard", title: "Standard", about: "At-least-once delivery; order isn't kept." },
        { value: "fifo", title: "FIFO", about: "First in, first out, each message once." }
      ],
      "standard"
    );
    const name = textInput({ placeholder: "my-queue", mono: true });
    const suffix = h("span", { class: "suffix mono", hidden: true }, ".fifo");
    const nameField = field2("Name", h("div", { class: "with-suffix" }, name, suffix), {
      constraint: "Up to 80 characters: letters, numbers, hyphens (-) and underscores (_). Case matters."
    });
    const fifo = () => type.value() === "fifo";
    const full = () => {
      const given = name.value.trim();
      return fifo() && !given.endsWith(".fifo") ? `${given}.fifo` : given;
    };
    const open = dialog({
      title: "Create queue",
      body: [h("div", { class: "field" }, h("label", null, "Type"), h("div", { class: "field-hint" }, "You can't change it once the queue is made."), type.el), nameField.el],
      action: "Create queue",
      confirm: async () => {
        const queue = full();
        const attributes = fifo() ? { FifoQueue: "true", ContentBasedDeduplication: "true" } : {};
        await sqs("CreateQueue", { QueueName: queue, Attributes: attributes });
        notice(`Created queue ${queue}`);
        location.hash = `#/s/sqs/${encodeURIComponent(queue)}`;
      }
    });
    const check = () => {
      suffix.hidden = !fifo() || name.value.trim().endsWith(".fifo");
      const problem = name.value ? queueNameProblem(full(), fifo()) : null;
      nameField.error(problem);
      open.enable(Boolean(name.value.trim()) && !problem);
    };
    open.enable(false);
    name.addEventListener("input", check);
    type.onChange(check);
  }
  var sqsBrowser = {
    noun: "queue",
    open: (item) => location.hash = `#/s/sqs/${encodeURIComponent(item.cells[0])}`,
    page: queuePage,
    create: newQueue
  };

  // main.ts
  var REFRESH_MS = 2e3;
  var REQUESTS_MS = 1e3;
  var KEEP = 1e3;
  BROWSERS.s3 = s3Browser;
  BROWSERS.sqs = sqsBrowser;
  BROWSERS.dynamodb = dynamodbBrowser;
  BROWSERS.cloudwatch = cloudwatchBrowser;
  BROWSERS.rds = rdsBrowser;
  var PAGES = {
    home,
    service: servicePage,
    requests: requestsPage
  };
  var update = null;
  function current() {
    const [, page, name, ...rest] = location.hash.split("/");
    if (page === "s" && name) return { page: "service", name: decodeURIComponent(name), path: rest.join("/") };
    if (page === "requests") return { page: "requests", name: "", path: "" };
    return { page: "home", name: "", path: "" };
  }
  function route() {
    const where = current();
    const main = $("main");
    if (where.page !== "requests") state.filter = "";
    closeDrawer();
    main.ondragenter = main.ondragleave = main.ondragover = main.ondrop = null;
    renderSide(where);
    const own2 = where.page === "service" ? BROWSERS[where.name] : void 0;
    const browser = own2 && (where.path || own2.nav) ? own2 : void 0;
    update = browser?.page ? browser.page(main, where.path) : PAGES[where.page](main, where.name);
    main.scrollTop = 0;
  }
  function refreshed() {
    renderStatus();
    renderPins();
    renderSide(current());
    if (!update && current().page === "service" && state.inventory) route();
    else update?.();
  }
  async function loadInventory() {
    try {
      const [health2, inventory] = await Promise.all([get("health"), get("inventory")]);
      const changed = JSON.stringify(inventory) !== JSON.stringify(state.inventory);
      const wasDown = state.down;
      state.health = health2;
      state.inventory = inventory;
      state.down = false;
      if (changed || wasDown) refreshed();
      else renderStatus();
    } catch {
      state.down = true;
      renderStatus();
    }
  }
  async function loadRequests() {
    try {
      const answer = await get(`requests?after=${state.last}`);
      if (answer.last < state.last) {
        state.requests = [];
        state.last = 0;
        return;
      }
      if (answer.requests.length) {
        state.requests = state.requests.concat(answer.requests).slice(-KEEP);
        state.last = answer.requests[answer.requests.length - 1].id;
        refreshed();
      }
    } catch {
    }
  }
  function every(ms, load) {
    void load();
    setInterval(() => {
      if (document.visibilityState === "visible") void load();
    }, ms);
  }
  function start3() {
    setUpTopBar();
    addEventListener("hashchange", route);
    route();
    every(REFRESH_MS, loadInventory);
    every(REQUESTS_MS, loadRequests);
  }
  start3();
})();
