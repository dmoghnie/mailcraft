const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");

const worker = readFileSync(join(__dirname, "../chrome-tab/worker.js"), "utf8");
function sharedTab(executeScript) {
    const event = { addListener() {} };
    const chrome = {
        runtime: { onMessage: event },
        tabs: { onRemoved: event, onUpdated: event, onReplaced: event },
        scripting: { executeScript }
    };
    const context = vm.createContext({ chrome, URL });
    vm.runInContext(worker, context);
    const grant = { tab: 1, document: "document", origin: "https://fixture.example", chat: "c2", generation: 0 };
    context.attached = grant;
    vm.runInContext("grant = attached", context);
    return {
        grant,
        action(action) {
            return context.act(grant, { id: 1, action: { action }, blocked: [], allowed: null });
        }
    };
}

test("Chrome's null injected result is a failed read, while empty visible text is valid", async () => {
    const results = [null, ""];
    const tab = sharedTab(async () => [{ documentId: "document", result: results.shift() }]);
    assert.equal((await tab.action("read_text")).ok, false);
    const empty = await tab.action("read_text");
    assert.equal(empty.ok, true);
    assert.equal(empty.result, "");
});

test("taking control while a read is pending discards private page data even after resuming", async () => {
    let resolve;
    const tab = sharedTab(() => new Promise((done) => { resolve = done; }));
    const pending = tab.action("read_text");
    tab.grant.paused = true;
    tab.grant.generation++;
    assert.equal((await tab.action("read_title")).reason, "paused");
    tab.grant.paused = false;
    tab.grant.generation++;
    resolve([{ documentId: "document", result: "private fixture" }]);
    const reply = await pending;
    assert.equal(reply.ok, false);
    assert.equal(reply.result, undefined);
});
