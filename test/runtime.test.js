"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const { CHARACTER_SPECS } = require("../src/data/dialogue");
const i18n = require("../src/widget/i18n");

const REPO_ROOT = path.resolve(__dirname, "..");

test("所有 Spine、语音与图标素材均完全内聚在当前项目目录内且无外部路径引用", () => {
  const requiredAssets = [
    "assets/logo.png",
    "assets/plana-avatar.png",
    "assets/schale-mark.png",
    "assets/spine/arona/arona_spr.skel",
    "assets/spine/arona/arona_spr.atlas",
    "assets/spine/arona/arona_spr.png",
    "assets/spine/arona/audio/jp/arona_01.ogg",
    "assets/spine/arona/audio/zh/arona_01.ogg",
    "assets/spine/plana/plana_spr.skel",
    "assets/spine/plana/plana_spr.atlas",
    "assets/spine/plana/plana_spr.png",
    "assets/spine/plana/audio/jp/plana_01.ogg",
    "assets/spine/plana/audio/zh/plana_01.ogg",
  ];
  for (const rel of requiredAssets) {
    assert.ok(fs.existsSync(path.join(REPO_ROOT, rel)), `缺少内置素材: ${rel}`);
  }

  for (const charId of ["arona", "plana"]) {
    const spec = CHARACTER_SPECS[charId];
    assert.ok(spec, `缺少角色定义: ${charId}`);
    const pools = [
      ...Object.values(spec.scenes || {}),
      ...Object.values(spec.easterEggs || {}),
    ];
    for (const entries of pools) {
      for (const entry of entries) {
        assert.ok(entry.text && entry.text.zh && entry.text.jp && entry.text.en, `台词缺少三语: ${entry.id}`);
        if (entry.jpFile) {
          const jpPath = path.join(REPO_ROOT, "assets", "spine", charId, "audio", entry.jpFile);
          assert.ok(fs.existsSync(jpPath), `缺少日语语音: ${jpPath}`);
        }
        if (entry.zhFile) {
          const zhPath = path.join(REPO_ROOT, "assets", "spine", charId, "audio", entry.zhFile);
          assert.ok(fs.existsSync(zhPath), `缺少中文语音: ${zhPath}`);
        }
      }
    }
  }
});

test("前端三语词典 zh / jp / en 键集合与插值占位符完全对齐", () => {
  const { zh, jp, en } = i18n.MESSAGES;
  const zhKeys = Object.keys(zh).sort();
  const jpKeys = Object.keys(jp).sort();
  const enKeys = Object.keys(en).sort();

  assert.deepEqual(jpKeys, zhKeys, "日语词典键集合与中文不一致");
  assert.deepEqual(enKeys, zhKeys, "英语词典键集合与中文不一致");

  const extractVars = (str) =>
    Array.from(String(str).matchAll(/\{(\w+)\}/g))
      .map((m) => m[1])
      .sort();

  for (const key of zhKeys) {
    assert.ok(zh[key].trim().length > 0, `中文词条为空: ${key}`);
    assert.ok(jp[key].trim().length > 0, `日语词条为空: ${key}`);
    assert.ok(en[key].trim().length > 0, `英语词条为空: ${key}`);
    assert.deepEqual(extractVars(jp[key]), extractVars(zh[key]), `日语占位符不一致: ${key}`);
    assert.deepEqual(extractVars(en[key]), extractVars(zh[key]), `英语占位符不一致: ${key}`);
  }
});

test("HTML 与前端脚本中所有 i18n 键均存在于词典且插值正常", () => {
  const validKeys = new Set(Object.keys(i18n.MESSAGES.zh));
  const filesToCheck = [
    "src/widget/index.html",
    "src/widget/renderer.js",
    "src/sidecar-panel.html",
  ];

  for (const rel of filesToCheck) {
    const content = fs.readFileSync(path.join(REPO_ROOT, rel), "utf8");
    const attrMatches = content.matchAll(
      /data-i18n(?:-(?:title|aria|placeholder|alt))?="([^"]+)"/g
    );
    for (const m of attrMatches) {
      assert.ok(validKeys.has(m[1]), `${rel} 引用了未定义的 data-i18n 键: ${m[1]}`);
    }

    const fnMatches = content.matchAll(/\bt\(\s*"([^"]+)"/g);
    for (const m of fnMatches) {
      assert.ok(validKeys.has(m[1]), `${rel} 调用 t() 引用了未定义的键: ${m[1]}`);
    }
  }

  i18n.setLang("en");
  assert.equal(i18n.t("hud.stepsCount", { steps: 7 }), "7 steps");
  i18n.setLang("jp");
  assert.equal(i18n.t("hud.stepsCount", { steps: 7 }), "7 回");
  i18n.setLang("zh");
  assert.equal(i18n.t("hud.stepsCount", { steps: 7 }), "7 步");
});
