// Copyright (C) 2026 Postquant Labs Incorporated
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.
//
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Runs the book in this working tree through the developer portal's build.
//
//   node scripts/docs-portal.mjs check     build, serve, run the portal's checks
//   node scripts/docs-portal.mjs preview   next dev, synced again on every edit
//
// The portal (developers.quip.network) is what publishes the book, so its
// own converter decides what a page may contain. This fetches the portal at
// PORTAL_COMMIT, installs it once under
// ${XDG_CACHE_HOME:-~/.cache}/xquad/portal/<commit>/ and runs its scripts
// unmodified; scripts/docs-portal-preload.mjs makes them see this tree as
// the newest release. Use the make targets, which check the Node version
// and pass the pin.
//
// Environment:
//   PORTAL_COMMIT  the portal commit to run, a full hash.
//   PORTAL_DIR     an existing portal checkout, dependencies installed, to
//                  run instead: for trying a portal change, such as a new
//                  drawing, before the pin moves. The sync writes its
//                  generated, gitignored files there.
//
// Exit codes:
//   0    pass
//   1    the build or one of the checks failed
//   2    setup error (portal unavailable, checkout in use)
//   130  interrupted

import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, realpathSync, renameSync, rmSync, watch, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { homedir, tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const PORTAL_URL = "https://gitlab.com/quip.network/developers.quip.network.git";
const CACHE = path.join(process.env.XDG_CACHE_HOME || path.join(homedir(), ".cache"), "xquad/portal");
const DEBOUNCE_MS = 300;
const STOP_MS = 5000;

const say = (message) => console.log(`docs-portal: ${message}`);

function fail(message, code = 2) {
    console.error(`docs-portal: ${message}`);
    process.exit(code);
}

// ---------- child processes ----------

const children = new Set();
let interrupted = false;

// Each child leads its own process group, because npm and next start more
// processes and stopping one means stopping all of them. `stopSignal` is
// what stop() asks with.
function start(command, args, { stopSignal = "SIGTERM", ...options }) {
    const child = spawn(command, args, { stdio: ["ignore", "inherit", "inherit"], detached: true, ...options });
    children.add(child);
    child.stopSignal = stopSignal;
    child.closed = new Promise((resolve) => {
        child.on("error", (error) => {
            console.error(`docs-portal: could not run ${command}: ${error.message}`);
            children.delete(child);
            resolve(127);
        });
        child.on("close", (code) => {
            children.delete(child);
            resolve(code ?? 1);
        });
    });
    return child;
}

// The exit code. Never returns once interrupted: the handler below is then
// what ends this process, after every child has stopped.
async function run(command, args, options) {
    const code = await start(command, args, options).closed;
    return interrupted ? new Promise(() => {}) : code;
}

async function stop(child) {
    const signal = (name) => {
        try {
            process.kill(-child.pid, name);
        } catch {
            // Already gone.
        }
    };
    signal(child.stopSignal);
    const timer = setTimeout(signal, STOP_MS, "SIGKILL");
    await child.closed;
    clearTimeout(timer);
}

for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) {
    process.on(signal, async () => {
        if (interrupted) return;
        interrupted = true;
        await Promise.all([...children].map(stop));
        process.exit(130);
    });
}

// ---------- the portal checkout ----------

// The sync writes into the checkout, so only one run can use it at a time.
function lock(directory) {
    const file = path.join(CACHE, `${createHash("sha256").update(directory).digest("hex").slice(0, 16)}.lock`);
    mkdirSync(CACHE, { recursive: true });
    const take = () => {
        try {
            writeFileSync(file, `${process.pid}\n`, { flag: "wx" });
            return true;
        } catch (error) {
            if (error.code !== "EEXIST") throw error;
            return false;
        }
    };
    if (!take()) {
        const holder = Number(readFileSync(file, "utf8"));
        if (isRunning(holder)) {
            fail(`${directory} is in use by another preview or check (process ${holder}). Stop it first; the lock is ${file}.`);
        }
        rmSync(file, { force: true });
        if (!take()) fail(`${directory} was just taken by another preview or check; the lock is ${file}.`);
    }
    process.on("exit", () => rmSync(file, { force: true }));
}

function isRunning(pid) {
    try {
        return pid > 0 && process.kill(pid, 0);
    } catch (error) {
        return error.code === "EPERM";
    }
}

async function portalCheckout() {
    if (process.env.PORTAL_DIR) {
        const directory = path.resolve(ROOT, process.env.PORTAL_DIR);
        if (!existsSync(path.join(directory, "scripts/sync-xquad.mjs"))) fail(`PORTAL_DIR=${directory} is not a developers.quip.network checkout.`);
        if (!existsSync(path.join(directory, "node_modules"))) fail(`PORTAL_DIR=${directory} has no node_modules; run npm ci --ignore-scripts there.`);
        lock(realpathSync(directory));
        return directory;
    }
    const commit = process.env.PORTAL_COMMIT ?? "";
    if (!/^[0-9a-f]{40}$/.test(commit)) fail(`PORTAL_COMMIT="${commit}" is not a full commit hash; run this through make.`);
    const directory = path.join(CACHE, commit);
    lock(directory);
    if (!existsSync(directory)) await install(commit, directory);
    return directory;
}

// Fetches and installs beside the final path, and moves into it only once
// everything worked, so an interrupted run never counts as installed.
async function install(commit, directory) {
    const partial = `${directory}.partial`;
    say(`installing the portal at ${commit} into ${directory}`);
    rmSync(partial, { recursive: true, force: true });
    mkdirSync(partial, { recursive: true });
    for (const [command, ...args] of [
        ["git", "init", "--quiet"],
        ["git", "fetch", "--quiet", "--depth=1", PORTAL_URL, commit],
        ["git", "-c", "advice.detachedHead=false", "checkout", "--quiet", "FETCH_HEAD"],
        ["npm", "ci", "--ignore-scripts", "--no-audit", "--no-fund"],
    ]) {
        if (await run(command, args, { cwd: partial })) fail(`could not install the portal: ${command} ${args.join(" ")} failed.`);
    }
    renameSync(partial, directory);
}

// ---------- the two commands ----------

const baseEnv = { ...process.env, NEXT_TELEMETRY_DISABLED: "1" };
// The portal would take the release this names instead of the newest one.
delete baseEnv.INCOMING_HOOK_BODY;

// The preload creates this file when it hands over the working tree's book.
const served = path.join(tmpdir(), `xquad-docs-served-${process.pid}`);
process.on("exit", () => rmSync(served, { force: true }));

const preload = pathToFileURL(path.join(ROOT, "scripts/docs-portal-preload.mjs")).href;
const syncEnv = {
    ...baseEnv,
    XQUAD_PORTAL_CACHE: path.join(CACHE, "gitlab"),
    XQUAD_PORTAL_SERVED: served,
    NODE_OPTIONS: `${process.env.NODE_OPTIONS ?? ""} --import=${preload}`.trim(),
};

// A page added by a patch release is missing here until main is merged
// back, and the portal's advice for a missing page is a line in moved.json,
// which would redirect a page that is about to return. Only a release below
// this tree's version counts: the preload hides the others from the portal.
// A shallow clone cannot tell what its branch contains.
function hintAtBackMerge() {
    const git = (...args) => spawnSync("git", args, { cwd: ROOT, encoding: "utf8" });
    const version = readFileSync(path.join(ROOT, "xqvm/Cargo.toml"), "utf8").match(/^version\s*=\s*"(\d+\.\d+\.\d+)/m)?.[1];
    const isEarlier = (tag) => tag.localeCompare(`v${version}`, "en", { numeric: true }) < 0;
    const tags = git("tag", "--list", "v*", "--sort=-version:refname").stdout ?? "";
    const last = tags.split("\n").find((tag) => /^v\d+\.\d+\.\d+$/.test(tag) && isEarlier(tag));
    if (!last || git("rev-parse", "--is-shallow-repository").stdout.trim() !== "false") return;
    if (git("merge-base", "--is-ancestor", `refs/tags/${last}`, "HEAD").status !== 1) return;
    console.error(
        `docs-portal: this branch does not contain ${last}. If the pages above are new in that release, ` +
            "back-merge main into dev, then rebase, or in CI run a new merge request pipeline; do not list them in moved.json.",
    );
}

// Runs a portal command that converts the book. If the portal stopped asking
// for it through the requests the preload answers, it would take the last
// real release, and every check would pass on a book nobody edited.
async function convert(portal, command, args) {
    rmSync(served, { force: true });
    const code = await run(command, args, { cwd: portal, env: syncEnv });
    if (code) hintAtBackMerge();
    if (code || existsSync(served)) return code;
    console.error("docs-portal: the portal never read the working tree's SUMMARY.md, so it converted some other book.");
    return 1;
}

function freePort() {
    return new Promise((resolve, reject) => {
        const server = createServer();
        server.on("error", reject);
        server.listen(0, "127.0.0.1", () => {
            const { port } = server.address();
            server.close(() => resolve(port));
        });
    });
}

async function check(portal) {
    // `prebuild` runs the sync, so this fails on markup it cannot convert.
    if (await convert(portal, "npm", ["run", "build"])) fail("the portal could not build the book; the reason is above.", 1);

    const port = await freePort();
    const base = `http://127.0.0.1:${port}`;
    const server = start("npm", ["start"], { cwd: portal, env: { ...baseEnv, PORT: String(port), HOSTNAME: "127.0.0.1" } });
    const failed = [];
    // smoke.mjs waits for the server, so it goes first.
    for (const [script, ...args] of [["smoke.mjs", base], ["check-xquad-urls.mjs", base], ["check-diagrams.mjs", "--base", base]]) {
        say(`running the portal's ${script}`);
        if (await run(process.execPath, [`scripts/${script}`, ...args], { cwd: portal, env: baseEnv })) failed.push(script);
    }
    await stop(server);
    if (failed.length) fail(`failed: ${failed.join(", ")}. The findings are above.`, 1);
    say("the portal builds this book, and its checks pass.");
}

async function preview(portal) {
    const sync = async () => {
        const code = await convert(portal, process.execPath, ["scripts/sync-xquad.mjs"]);
        if (code) say("the sync failed, so the preview still shows the last book that converted. Fix the page and save.");
    };
    await sync();

    let timer;
    let syncing = false;
    let stale = false;
    const resync = async () => {
        stale = true;
        if (syncing) return;
        syncing = true;
        while (stale) {
            stale = false;
            await sync();
        }
        syncing = false;
    };
    watch(path.join(ROOT, "docs/book"), { recursive: true }, (_, file) => {
        if (file !== "moved.json" && !file?.startsWith(`src${path.sep}`)) return;
        clearTimeout(timer);
        timer = setTimeout(resync, DEBOUNCE_MS);
    });

    say("the book is under /docs/xquad at the address below. Edits to docs/book/src are picked up as you save.");
    // Asked to stop, next dev first starts a telemetry process outside its
    // group, which then never exits. Killed, it cannot, and it has nothing
    // to save.
    const options = { cwd: portal, env: baseEnv, stopSignal: "SIGKILL" };
    process.exit(await run("npm", ["run", "dev", "--", "--hostname", "localhost"], options));
}

// ---------- run ----------

const command = { check, preview }[process.argv[2]];
if (!command) fail("usage: node scripts/docs-portal.mjs check|preview");
await command(await portalCheckout());
