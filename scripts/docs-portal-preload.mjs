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
// Presents the working tree to the developer portal as an xquad release.
//
// The portal builds the book from a release tag: its scripts/sync-xquad.mjs
// asks the GitLab API for the newest tag whose docs:build passed, then for
// that tag's files. Loaded with `node --import`, this module wraps `fetch`
// so the unmodified script finds one more release, the stand-in, whose
// files are the ones on disk. scripts/docs-portal.mjs is what loads it.
//
// The stand-in is named after the workspace version without its prerelease
// suffix (0.8.0-dev becomes v0.8.0), and any release at or above it is
// taken out of the tag list so that it is the newest. Everything about it
// is answered here. Every other request goes to gitlab.com, so the history
// the book's redirects are worked out from is the one the portal reads.
//
// A request about the stand-in that is not recognised is an error, never a
// pass-through: a portal change that asks for something new then fails when
// the pin in the Makefile moves, instead of getting GitLab's answer about a
// tag that does not exist or is not this tree.
//
// Environment:
//   XQUAD_PORTAL_CACHE  directory for answers about real releases, which do
//                       not change: raw files at a tag, compares of two
//                       tags. Unset, nothing is cached. The tag list never is.

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

const ROOT = path.resolve(import.meta.dirname, "..");
const BOOK = "docs/book";
const PROJECT = /^\/api\/v4\/projects\/(?:80173065|quip\.network%2Fxquad)(\/.*)$/i;
// The stand-in's pipeline. GitLab numbers pipelines from 1.
const PIPELINE = "0";
const RELEASE_TAG = /^v\d+\.\d+\.\d+$/;

const askGitLab = globalThis.fetch;
const commits = new Map(); // release tag -> its commit, from the tag list
let servedBook = false;

let standInName;
function standIn() {
    if (!standInName) {
        const manifest = readFileSync(path.join(ROOT, "xqvm/Cargo.toml"), "utf8");
        const version = manifest.match(/^version\s*=\s*"(\d+\.\d+\.\d+)/m)?.[1];
        if (!version) throw new Error("no version in xqvm/Cargo.toml to name the working tree's release after");
        standInName = `v${version}`;
    }
    return standInName;
}

function git(args, env) {
    return execFileSync("git", args, {
        cwd: ROOT,
        encoding: "utf8",
        env: { ...process.env, ...env },
        maxBuffer: 1 << 28,
        stdio: ["ignore", "pipe", "pipe"],
    });
}

function json(body, nextPage = "") {
    return Response.json(body, { headers: { "x-next-page": nextPage } });
}

function compareVersions(a, b) {
    const [x, y] = [a, b].map((tag) => tag.slice(1).split(".").map(Number));
    return x[0] - y[0] || x[1] - y[1] || x[2] - y[2];
}

// The real tag list, one page at a time as GitLab serves it, with the
// stand-in as the newest release.
async function tagList(input, init, page) {
    const response = await askGitLab(input, init);
    if (!response.ok) return response;
    const tags = await response.json();
    for (const tag of tags) commits.set(tag.name, tag.commit?.id);
    const older = tags.filter(({ name }) => !RELEASE_TAG.test(name) || compareVersions(name, standIn()) < 0);
    return json(page === "1" ? [{ name: standIn() }, ...older] : older, response.headers.get("x-next-page") ?? "");
}

// The book's files as they are on disk: untracked pages count, gitignored
// ones and tracked ones that are gone do not.
function bookFiles() {
    const listed = git(["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", BOOK]);
    return [...new Set(listed.split("\0"))].filter((file) => file && existsSync(path.join(ROOT, file)));
}

// What moved under docs/book since a release, in the shape of GitLab's
// compare. `git diff` does not see untracked files, so a page moved with a
// plain `mv` would look deleted; the book is staged into a throwaway index
// first, which leaves the real one alone.
function changesSince(tag) {
    try {
        git(["rev-parse", "--verify", "--quiet", `refs/tags/${tag}^{commit}`]);
    } catch {
        throw new Error(`this clone has no release tag ${tag} to compare the working tree with; run: git fetch --tags origin`);
    }
    const scratch = mkdtempSync(path.join(tmpdir(), "xquad-docs-index-"));
    try {
        const env = { GIT_INDEX_FILE: path.join(scratch, "index") };
        git(["read-tree", "HEAD"], env);
        git(["add", "--all", "--", BOOK], env);
        const fields = git(["diff", "--cached", "-M", "--name-status", "-z", `refs/tags/${tag}`, "--", BOOK], env).split("\0");
        const diffs = [];
        while (fields.length > 1) {
            const renamed = fields.shift().startsWith("R");
            const from = fields.shift();
            diffs.push({ renamed_file: renamed, old_path: from, new_path: renamed ? fields.shift() : from });
        }
        return { compare_timeout: false, diffs };
    } finally {
        rmSync(scratch, { recursive: true, force: true });
    }
}

function answerForStandIn(endpoint, params) {
    const name = standIn();
    if (endpoint === "/pipelines" && params.get("ref") === name) return json([{ id: Number(PIPELINE) }]);
    if (endpoint === `/pipelines/${PIPELINE}/jobs`) return json([{ name: "docs:build" }]);
    if (endpoint === "/repository/compare" && params.get("to") === name) return json(changesSince(params.get("from")));
    if (params.get("ref") === name) {
        if (endpoint === "/repository/tree" && params.get("path") === BOOK && params.get("recursive") === "true") {
            return json(bookFiles().map((file) => ({ type: "blob", path: file })));
        }
        const file = endpoint.match(/^\/repository\/files\/([^/]+)\/raw$/)?.[1];
        if (file && bookFiles().includes(decodeURIComponent(file))) {
            const source = decodeURIComponent(file);
            if (source === `${BOOK}/src/SUMMARY.md`) servedBook = true;
            return new Response(readFileSync(path.join(ROOT, source)));
        }
    }
    throw new Error(
        `scripts/docs-portal-preload.mjs has no answer for this request about ${name}, the working tree's stand-in release. ` +
            "If the portal's scripts changed, teach the preload the new request.",
    );
}

// Serves an answer about real releases from disk when it is there. The key
// carries each tag's commit, so a tag that was moved is asked about again.
async function cached(input, init, url, tags) {
    const directory = process.env.XQUAD_PORTAL_CACHE;
    if (!directory || !tags.every((tag) => commits.get(tag))) return askGitLab(input, init);
    const key = [url.href, ...tags.map((tag) => commits.get(tag))].join("\n");
    const file = path.join(directory, createHash("sha256").update(key).digest("hex"));
    if (existsSync(file)) return new Response(readFileSync(file));

    const response = await askGitLab(input, init);
    if (!response.ok) return response;
    const body = Buffer.from(await response.arrayBuffer());
    // GitLab giving up on a compare is not the answer to it.
    if (!url.pathname.endsWith("/compare") || JSON.parse(body).compare_timeout === false) {
        mkdirSync(directory, { recursive: true });
        writeFileSync(`${file}.${process.pid}`, body);
        renameSync(`${file}.${process.pid}`, file);
    }
    return new Response(body);
}

globalThis.fetch = async function fetch(input, init) {
    const url = new URL(input instanceof Request ? input.url : input);
    const endpoint = url.hostname === "gitlab.com" ? url.pathname.match(PROJECT)?.[1] : undefined;
    if (!endpoint) return askGitLab(input, init);

    const params = url.searchParams;
    if (endpoint === "/repository/tags") return tagList(input, init, params.get("page") ?? "1");

    const mentions = [...params.values(), ...endpoint.split("/").map(decodeURIComponent)];
    if (mentions.includes(standIn()) || `${endpoint}/`.startsWith(`/pipelines/${PIPELINE}/`)) {
        try {
            return answerForStandIn(endpoint, params);
        } catch (error) {
            error.retryable = false; // What sync-xquad.mjs reads before it retries.
            throw error;
        }
    }
    if (/^\/repository\/files\/[^/]+\/raw$/.test(endpoint)) return cached(input, init, url, [params.get("ref")]);
    if (endpoint === "/repository/compare") return cached(input, init, url, [params.get("from"), params.get("to")]);
    return askGitLab(input, init);
};

// If the sync stopped asking through the requests above, it would take the
// last real release and every check would pass on a book nobody edited.
if (path.basename(process.argv[1] ?? "") === "sync-xquad.mjs") {
    process.on("exit", (code) => {
        if (code === 0 && !servedBook) {
            console.error("docs-portal: the sync finished without reading the working tree's SUMMARY.md, so it converted some other book.");
            process.exitCode = 1;
        }
    });
}
