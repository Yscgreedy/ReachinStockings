// Validate both the delivery GLB and its standard-only control.
"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");

function unpack(bytes) {
    assert.equal(bytes.toString("ascii", 0, 4), "glTF");
    assert.equal(bytes.readUInt32LE(4), 2);
    assert.equal(bytes.readUInt32LE(8), bytes.length);
    const end = 20 + bytes.readUInt32LE(12);
    assert.equal(bytes.toString("ascii", 16, 20), "JSON");
    assert.equal(bytes.toString("ascii", end + 4, end + 8), "BIN\0");
    assert.equal(bytes.readUInt32LE(end), bytes.length - end - 8);
    return [JSON.parse(bytes.toString("utf8", 20, end)), bytes.subarray(end + 8)];
}

function pack(doc, bin) {
    const json = Buffer.from(JSON.stringify(doc));
    const padded = Buffer.alloc((json.length + 3) & ~3, 0x20);
    json.copy(padded);
    const header = Buffer.alloc(20);
    header.write("glTF");
    header.writeUInt32LE(2, 4);
    header.writeUInt32LE(28 + padded.length + bin.length, 8);
    header.writeUInt32LE(padded.length, 12);
    header.write("JSON", 16);
    const binHeader = Buffer.alloc(8);
    binHeader.writeUInt32LE(bin.length);
    binHeader.write("BIN\0", 4);
    return Buffer.concat([header, padded, binHeader, bin]);
}

function standardControl(bytes) {
    const [doc, bin] = unpack(bytes);
    assert.equal(doc.scenes[0].name, "ReachinStockingsScene");
    const extras = doc.materials[0].extras.reachin_stockings;
    const extraIds = [
        extras.texture_bindings.micro_normal.texture,
        extras.texture_bindings.optics?.texture,
    ].filter((index) => index !== undefined);
    const firstView = doc.images[doc.textures[extraIds[0]].source].bufferView;
    const cutoff = doc.bufferViews[firstView].byteOffset;
    assert.equal(extraIds.length, doc.textures.length - 3);
    assert.equal(cutoff % 4, 0);
    assert.ok(cutoff < bin.length);
    for (const material of doc.materials) {
        delete material.extras.reachin_stockings;
        if (Object.keys(material.extras).length === 0) delete material.extras;
    }
    doc.textures.length = 3;
    doc.images.length = 3;
    delete doc.samplers;
    doc.bufferViews.length = firstView;
    doc.buffers[0].byteLength = cutoff;
    return pack(doc, bin.subarray(0, cutoff));
}

async function main() {
    const [, , validatorModule, ...files] = process.argv;
    assert.ok(validatorModule && files.length > 0, "supply validator module and engineering GLBs");
    const validator = require(validatorModule);
    for (const filename of files) {
        const actual = fs.readFileSync(filename);
        const control = standardControl(actual);
        let embeddedWarnings;
        for (const [mode, bytes] of [["embedded", actual], ["standard-only", control]]) {
            const result = await validator.validateBytes(bytes, {
                format: "glb", maxIssues: 0, writeTimestamp: false,
            });
            const { numErrors, numWarnings, numInfos, numHints, messages } = result.issues;
            const codes = messages.reduce((totals, { code }) => {
                totals[code] = (totals[code] || 0) + 1;
                return totals;
            }, {});
            console.log(JSON.stringify({
                filename, mode, bytes: bytes.length, numErrors, numWarnings, numInfos, numHints, codes,
            }));
            assert.equal(numErrors, 0, JSON.stringify(messages.filter((m) => m.severity === 0).slice(0, 10)));
            const warnings = messages.filter((m) => m.severity === 1)
                .map(({ code, pointer }) => JSON.stringify([code, pointer])).sort();
            if (mode === "embedded") embeddedWarnings = warnings;
            else assert.deepEqual(warnings, embeddedWarnings, "new standard glTF warnings");
        }
    }
}

main().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
