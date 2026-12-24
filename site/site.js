// The site's behaviour: the theme, the language you read in, copying code, the menu on a phone, and the search.
"use strict";
(() => {
  const $ = (s, from = document) => from.querySelector(s);
  const $$ = (s, from = document) => [...from.querySelectorAll(s)];
  const root = document.body.dataset.root;
  const store = {
    get(key) { try { return localStorage.getItem(key); } catch (e) { return null; } },
    set(key, value) { try { value ? localStorage.setItem(key, value) : localStorage.removeItem(key); } catch (e) {} },
  };

  // Theme: the system's, then light, then dark.
  const theme = $("button.theme"), themes = ["", "light", "dark"];
  let chosen = Math.max(0, themes.indexOf(document.documentElement.dataset.theme || ""));
  const showTheme = () => {
    if (themes[chosen]) document.documentElement.dataset.theme = themes[chosen];
    else delete document.documentElement.dataset.theme;
    const name = ["System", "Light", "Dark"][chosen];
    $("span", theme).textContent = name;
    theme.setAttribute("aria-label", "Theme: " + name.toLowerCase());
  };
  theme.addEventListener("click", () => {
    chosen = (chosen + 1) % 3;
    store.set("theme", themes[chosen]);
    showTheme();
  });
  showTheme();

  // The home page's program, in the language read last.
  const tabs = $$(".tabs button");
  const pick = language => {
    if (!tabs.some(t => t.dataset.language === language)) language = "python";
    tabs.forEach(t => t.setAttribute("aria-pressed", t.dataset.language === language));
    $$("[data-program]").forEach(p => p.classList.toggle("shown", p.dataset.program === language));
  };
  tabs.forEach(t => t.addEventListener("click", () => { pick(t.dataset.language); store.set("language", t.dataset.language); }));
  if (tabs.length) pick(store.get("language"));

  // Links to "the tutorial" open the one in the language read last.
  const tutorial = $(".languages [aria-current]");
  if (tutorial) store.set("language", tutorial.dataset.language);
  $$("a[data-tutorial]").forEach(a => a.addEventListener("click", () => {
    const language = store.get("language");
    if (["python", "rust", "c"].includes(language)) a.href = `${root}tutorial/${language}/`;
  }));

  // The section being read: marked in the list beside the text, and kept when the language changes.
  const sections = $$("article :is(h2, h3, h4)[id]"), entries = $$(".contents a");
  let now = "";
  const follow = () => {
    let at = sections.filter(h => h.getBoundingClientRect().top < 120).pop();
    if (sections.length && innerHeight + scrollY >= document.documentElement.scrollHeight - 2 && scrollY > 0)
      at = sections.filter(h => h.getBoundingClientRect().top < innerHeight / 2).pop() || at;
    now = at ? at.id : "";
    let listed = null;  // (the list leaves out the deepest headings: mark the one above)
    for (const h of sections) {
      const entry = entries.find(a => a.hash === "#" + h.id);
      if (entry) listed = entry;
      if (h.id === now) break;
    }
    entries.forEach(a => a.classList.toggle("now", !!now && a === listed));
  };
  if (sections.length) {
    addEventListener("scroll", follow, { passive: true });
    follow();
  }
  $$(".languages a").forEach(a => a.addEventListener("click", () => {
    store.set("language", a.dataset.language);
    if (a.dataset.sections) a.hash = JSON.parse(a.dataset.sections)[now] || "";
  }));

  // Copying code.
  $$(".code").forEach(box => {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "copy";
    button.textContent = "Copy";
    button.addEventListener("click", async () => {
      let done = true;
      try { await navigator.clipboard.writeText($("code", box).textContent + "\n"); } catch (e) { done = false; }
      button.textContent = done ? "Copied" : "Select the text to copy it";
      button.classList.add("done");
      setTimeout(() => { button.textContent = "Copy"; button.classList.remove("done"); }, 1600);
    });
    box.append(button);
  });

  // The menu on a narrow screen.
  const menu = $("#menu"), open = $(".open-menu");
  const showMenu = on => {
    menu.classList.toggle("open", on);
    open.setAttribute("aria-expanded", on);
    open.textContent = on ? "Close" : "Menu";
  };
  if (menu) {
    open.addEventListener("click", () => showMenu(!menu.classList.contains("open")));
    menu.addEventListener("click", e => { if (e.target.closest("a")) showMenu(false); });
    addEventListener("keydown", e => {
      if (e.key === "Escape" && menu.classList.contains("open")) { showMenu(false); open.focus(); }
    });
    const here = $("[aria-current]", menu);
    if (here && here.offsetParent) menu.scrollTop = here.offsetTop - menu.clientHeight / 2;
  }

  // Search: search.json holds [page, heading, address, text] for every section, read when the box is first used.
  const input = $(".search input"), found = $("#found");
  let index = null, at = -1;
  const load = () => index = index || fetch(root + "search.json").then(r => {
    if (!r.ok) throw new Error(r.status);
    return r.json();
  }).then(all => {
    for (const entry of all) entry.push(entry[1].toLowerCase(), entry[0].toLowerCase(), entry[3].toLowerCase());
    return all;
  });
  const mark = i => {
    const all = $$("a", found);
    at = all.length ? (i + all.length) % all.length : -1;
    all.forEach((a, n) => a.setAttribute("aria-selected", n === at));
    if (at >= 0) { all[at].scrollIntoView({ block: "nearest" }); input.setAttribute("aria-activedescendant", all[at].id); }
    else input.removeAttribute("aria-activedescendant");
  };
  const close = () => { found.hidden = true; input.setAttribute("aria-expanded", "false"); mark(-1); at = -1; };
  const message = text => { const p = document.createElement("p"); p.textContent = text; found.replaceChildren(p); };
  const search = async () => {
    const asked = input.value, words = asked.toLowerCase().split(/\s+/).filter(Boolean);
    if (!words.length) { close(); return; }
    let all;
    try { all = await load(); } catch (e) {
      index = null;
      message("The search index did not load. Check the connection and type again.");
      found.hidden = false;
      return;
    }
    if (asked !== input.value) return;
    const hits = [], reading = $(".languages [aria-current]"), chosenLanguage = reading ? reading.dataset.language : store.get("language") || "python";
    for (const [page, heading, address, text, h, p, t] of all) {
      let score = 0;
      for (const w of words) {
        const s = (h === w ? 40 : h.split(/[^\w]+/).includes(w) ? 15 : 0) + (h.startsWith(w) ? 12 : 0) + (h.includes(w) ? 20 : 0) + (p.includes(w) ? 6 : 0) + (t.includes(w) ? 3 : 0);
        if (!s) { score = 0; break; }
        score += s;
      }
      if (score && new RegExp(`^(tutorial|reference)/${chosenLanguage}/`).test(address)) score += 9;  // the language being read comes first
      if (score) hits.push({ score, page, heading, address, text, where: t.indexOf(words[0]) });
    }
    hits.sort((a, b) => b.score - a.score);
    if (!hits.length) message(`Nothing here mentions “${asked.trim()}”. Try one shorter word.`);
    else found.replaceChildren(...hits.slice(0, 12).map((hit, i) => {
      const a = document.createElement("a"), b = document.createElement("b"), page = document.createElement("small");
      const text = document.createElement("small");
      a.href = root + hit.address;
      a.id = "found-" + i;
      a.setAttribute("role", "option");
      a.tabIndex = -1;
      b.textContent = hit.heading;
      page.textContent = hit.page;
      const from = Math.max(0, hit.where - 40);
      text.textContent = !hit.text ? "" : (from ? "…" : "") + hit.text.slice(from, from + 130) + (hit.text.length > from + 130 ? "…" : "");
      a.append(b, page, text);
      return a;
    }));
    found.hidden = false;
    input.setAttribute("aria-expanded", "true");
    mark(0);
  };
  input.addEventListener("focus", () => { load().catch(() => { index = null; }); if (input.value) search(); });
  input.addEventListener("input", search);
  input.addEventListener("keydown", e => {
    if (e.key === "Escape") { close(); input.blur(); }
    else if (e.key === "ArrowDown") { e.preventDefault(); mark(at + 1); }
    else if (e.key === "ArrowUp") { e.preventDefault(); mark(at - 1); }
    else if (e.key === "Enter" && at >= 0) { $$("a", found)[at].click(); }
  });
  found.addEventListener("click", e => { if (e.target.closest("a")) { close(); input.blur(); } });
  document.addEventListener("click", e => { if (!e.target.closest(".search")) close(); });
  document.addEventListener("keydown", e => {
    if (e.key === "/" && !e.ctrlKey && !e.metaKey && !e.altKey && !/^(INPUT|TEXTAREA)$/.test(document.activeElement.tagName)) {
      e.preventDefault();
      input.focus();
    }
  });
})();
