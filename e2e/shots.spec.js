import { test } from "@playwright/test";
import { open } from "./harness.js";
import { snapshot, item, member, workspace } from "./fixtures.js";

// Screenshots for looking at, not assertions: `npm run shots` writes them to shots/ and re-shoots the README's images.
test.skip(process.env.SHOTS !== "1", "run with npm run shots");

const iso = (hours) => new Date(Date.now() - hours * 3600_000).toISOString();

/** One review row; `members` defaults to one PR in `Core`. */
const row = (id, title, author, tier, extra, members) => {
  const m = members ?? [member({ id, number: id, repo: "Core" })];
  return item({ key: `r${id}`, id, title, author, tier, members: m, ...extra });
};
const pr = (id, repo) => member({ id, number: id, repo });

/** Made-up people, repos and tickets, shaped like the README's list. */
function rows() {
  return [
    row(4350, "fix: retry the token refresh once before signing out", "Mira Holt", "urgent",
      { required: true, comments: { total: 2, openThreads: 1 }, createdAt: iso(240), updatedAt: iso(12) }),
    row(4239, "ENG-179: hide the beta branch from the user settings tree", "Jonas Weber", "normal",
      { required: false, ticket: "ENG-179", comments: { total: 4, openThreads: 2 }, createdAt: iso(312), updatedAt: iso(120) }),
    row(4412, "ENG-281: incident form adjustments (points 1–6)", "Ana Ruiz", "normal",
      { required: false, ticket: "ENG-281", branch: "ENG-281", comments: { total: 19, openThreads: 9 }, createdAt: iso(26), updatedAt: iso(3) },
      [pr(4412, "Web"), pr(4411, "Core")]),
    row(4420, "ENG-220: a live layer gets only its own filters (the sub-filter broke the live session)", "Ana Ruiz", "normal",
      { required: false, ticket: "ENG-220", branch: "ENG-220", approvals: 1, comments: { total: 12, openThreads: 0 }, createdAt: iso(30), updatedAt: iso(3) },
      [pr(4420, "Web"), pr(4419, "Core")]),
    row(4401, "chore: bump the map tiles cache to 30 days", "Lena Ortiz", "normal",
      { required: false, createdAt: iso(50), updatedAt: iso(20) }),
    row(4377, "feat(api): page the audit log by cursor", "Tomas Berg", "low",
      { required: false, comments: { total: 1, openThreads: 0 }, createdAt: iso(100), updatedAt: iso(60) }),
  ];
}

const shoot = async (page, theme, path) => {
  await open(page, snapshot({ items: rows(), settings: { theme } }));
  await page.locator(".row").first().waitFor();
  await page.evaluate(() => document.fonts.ready);
  await page.screenshot({ path });
};

for (const theme of ["dark", "light"]) {
  for (const [size, width] of [["wide", 1135], ["narrow", 480]]) {
    test(`${theme} ${size}`, async ({ page }) => {
      await page.setViewportSize({ width, height: 900 });
      await shoot(page, theme, `shots/list-${theme}-${size}.png`);
    });
  }
}

/** The README's workspaces: a company one on Azure DevOps and Jira, a side project on GitHub and Linear. */
const acme = () =>
  workspace("acme", "Acme", {
    azureDevOps: { organization: "acme-corp", teams: ["Payments"] },
    tracker: { kind: "jira", site: "acme.atlassian.net", keys: ["ENG"] },
  });
const side = () =>
  workspace("side", "Side project", {
    azureDevOps: { organization: "", teams: [] },
    tracker: { kind: "linear", workspace: "sideproject", keys: ["SID"] },
  });

/** Acme's list with a row in each of the tabs that have one. */
function acmeRows() {
  return [
    ...rows(),
    row(4388, "fix(auth): refresh the session before the token expires", "Priya Nair", "normal",
      { state: "reReview", members: [member({ id: 4388, number: 4388, repo: "Core", state: "reReview" })], createdAt: iso(70), updatedAt: iso(6) }),
    row(4402, "feat(ui): keyboard shortcuts for the incident form", "Rado Dev", "normal",
      { state: "mine", actionable: true, members: [member({ id: 4402, number: 4402, repo: "Web", state: "mine" })], createdAt: iso(40), updatedAt: iso(2), comments: { total: 3, openThreads: 1 } }),
    row(4296, "chore: pin the build image", "Jonas Weber", "low",
      { state: "approved", actionable: false, members: [member({ id: 4296, number: 4296, repo: "Core", state: "approved" })], createdAt: iso(90), updatedAt: iso(30) }),
  ];
}

/** The side project's list: two GitHub PRs. */
function sideRows() {
  const gh = (id, title, state) =>
    row(id, title, "nora-example", "normal", {
      provider: "github", state, required: false, ticket: id === 88 ? "SID-14" : null, branch: id === 88 ? "SID-14" : "feature/x",
      comments: { total: 1, openThreads: 0 }, createdAt: iso(id === 88 ? 6 : 52), updatedAt: iso(id === 88 ? 2 : 20),
      members: [member({ id, number: id, repo: "side-app", provider: "github", state, url: `https://github.com/acme/side-app/pull/${id}` })],
    });
  return [gh(88, "Onboarding checklist on first login", "needsReview"), gh(91, "Cache the release list", "reReview")];
}

function readmeSnapshot(theme, activeId = "acme") {
  const onSide = activeId === "side";
  return snapshot({
    items: onSide ? sideRows() : acmeRows(),
    hasPat: !onSide,
    hasGithubToken: onSide,
    saved: { acme: { pat: true, githubToken: false }, side: { pat: false, githubToken: true } },
    settings: { theme, workspaces: [acme(), side()], activeWorkspace: activeId },
  });
}

const settled = async (page) => {
  await page.mouse.move(0, 0);
  await page.evaluate(() => document.fonts.ready);
  await page.waitForTimeout(150);
};

/** The list and settings at the width of the README column's images; a shot's height is its content's. */
test.describe("README", () => {
  test.use({ viewport: { width: 640, height: 447 }, deviceScaleFactor: 2 });

  for (const [theme, file] of [["dark", "review-list"], ["light", "review-list-light"]]) {
    test(`the review list, ${theme}`, async ({ page }) => {
      await open(page, readmeSnapshot(theme));
      await page.locator(".row").first().waitFor();
      await settled(page);
      await page.screenshot({ path: `docs/screenshots/${file}.png` });
    });
  }

  test("the workspace picker", async ({ page }) => {
    await open(page, readmeSnapshot("dark"));
    await page.locator(".row").first().waitFor();
    await page.locator(".ws-chip").click();
    await page.locator(".ws-picker").waitFor();
    await settled(page);
    await page.screenshot({ path: "docs/screenshots/workspace-picker.png", clip: { x: 0, y: 0, width: 640, height: 292 } });
  });

  test("the second workspace", async ({ page }) => {
    await open(page, readmeSnapshot("dark", "side"));
    await page.locator(".row").first().waitFor();
    await settled(page);
    await page.screenshot({ path: "docs/screenshots/second-workspace.png", clip: { x: 0, y: 0, width: 640, height: 205 } });
  });

  for (const [tab, theme, height, file] of [
    ["workspaces", "dark", 925, "settings-workspaces"],
    ["general", "light", 640, "settings-general"],
    ["counter", "dark", 600, "settings-counter"],
  ]) {
    test(`settings, ${tab}`, async ({ page }) => {
      await page.setViewportSize({ width: 640, height });
      await open(page, readmeSnapshot(theme));
      await page.getByTitle("Settings").click();
      await page.locator(`#settings-tab-${tab}`).click();
      await settled(page);
      await page.screenshot({ path: `docs/screenshots/${file}.png` });
    });
  }
});

/** The counter in five states, each rendered by the app's own counter window, on one stage. */
test.describe("README counter", () => {
  test.use({ deviceScaleFactor: 1.5 });

  const STATES = [
    { reviews: 0, mine: 0, caption: "All clear" },
    { reviews: 5, mine: 1, caption: "A typical day" },
    { reviews: 14, mine: 3, caption: "Getting busy" },
    { reviews: 42, mine: 9, caption: "Piling up" },
    { reviews: 0, mine: 0, problem: true, caption: "No token yet" },
  ];

  test("the counter", async ({ page, context }) => {
    const shots = [];
    for (const s of STATES) {
      const p = await context.newPage();
      await p.setViewportSize({ width: 260, height: 110 });
      const items = [
        ...Array.from({ length: s.reviews }, (_, i) => item({ id: 1 + i, key: `r${i}` })),
        ...Array.from({ length: s.mine }, (_, i) => item({ id: 500 + i, key: `m${i}`, state: "mine" })),
      ];
      const settings = { pillScale: 200, counter: { reviews: null, mine: null, logo: "#ffffff", restOpacity: 100, hoverOpacity: 8 } };
      await open(p, snapshot({ items, hasPat: !s.problem, settings }), "pill");
      await p.locator(".pill").waitFor();
      await p.evaluate(() => document.fonts.load("800 32px Nunito"));
      await p.waitForTimeout(200);
      const box = await p.evaluate(() => {
        const rects = [...document.querySelectorAll(".pill > *")].filter((e) => !e.hidden).map((e) => e.getBoundingClientRect());
        const x = Math.min(...rects.map((r) => r.left)) - 8;
        const y = Math.min(...rects.map((r) => r.top)) - 8;
        return { x, y, width: Math.max(...rects.map((r) => r.right)) + 8 - x, height: Math.max(...rects.map((r) => r.bottom)) + 8 - y };
      });
      shots.push({ ...s, box, png: (await p.screenshot({ clip: box, omitBackground: true, animations: "disabled" })).toString("base64") });
      await p.close();
    }

    const stage = await context.newPage();
    await stage.setViewportSize({ width: 920, height: 240 });
    await open(stage, snapshot());
    await stage.evaluate(() => document.fonts.load("800 14px Nunito"));
    await stage.evaluate((tiles) => {
      document.documentElement.style.background = "transparent";
      document.body.removeAttribute("data-view");
      document.body.style.cssText = "margin:0;background:transparent";
      document.body.innerHTML = `
        <div id="stage" style="width:920px;height:240px;box-sizing:border-box;border-radius:24px;overflow:hidden;display:flex;align-items:center;justify-content:space-around;padding:0 24px;
          background:radial-gradient(620px 260px at 12% 0%,rgba(29,158,117,.40),transparent 70%),radial-gradient(520px 280px at 100% 100%,rgba(109,158,246,.26),transparent 70%),linear-gradient(135deg,#131b24,#0b1016);
          font:800 14px/1 Nunito,sans-serif;color:rgba(255,255,255,.58)">
          ${tiles.map((t) => `
            <div style="display:flex;flex-direction:column;align-items:center;gap:22px;min-width:140px">
              <img src="data:image/png;base64,${t.png}" width="${t.box.width}" height="${t.box.height}" alt="">
              <span>${t.caption}</span>
            </div>`).join("")}
        </div>`;
    }, shots);
    await stage.waitForTimeout(200);
    await stage.locator("#stage").screenshot({ path: "docs/screenshots/counter.png", omitBackground: true });
  });
});
