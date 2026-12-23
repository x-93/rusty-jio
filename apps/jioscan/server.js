// JioScan + JGI Express + Socket.IO + jiopad wRPC bridge server
const express = require('express');
const fs = require('fs');
const http = require('http');
const net = require('net');
const path = require('path');
const { Server: SocketIOServer } = require('socket.io');

const JIOPAD_HOST = process.env.JIOPAD_RPC_HOST || '127.0.0.1';
const JIOPAD_PORT = parseInt(process.env.JIOPAD_RPC_PORT || '17110', 10);
const POLL_MS = parseInt(process.env.JIOSCAN_POLL_MS || '200', 10);
const SOMPI_PER_JIO = 100_000_000;
const MAX_CACHED_BLOCKS = 2000;
const BFS_SEED_DEPTH = 120;

function toHex(val) {
    if (!val) return '';
    if (typeof val === 'string') return val;
    if (Array.isArray(val)) {
        return val.map((b) => Number(b).toString(16).padStart(2, '0')).join('');
    }
    return String(val);
}

function hexToByteArray(hex) {
    const clean = (hex || '').trim();
    const out = [];
    for (let i = 0; i < clean.length; i += 2) {
        out.push(parseInt(clean.slice(i, i + 2), 16));
    }
    return out;
}

function compactBitsToDifficulty(bits) {
    if (!bits) return 1;
    const exp = (bits >>> 24) & 0xff;
    const mant = bits & 0x007fffff;
    if (mant === 0) return 1;
    // Relative to devnet max target (0x207fffff -> difficulty 1)
    const expDiff = 0x20 - exp;
    return Math.max(1, (0x7fffff / mant) * Math.pow(256, expDiff));
}

function wrpcCall(reqObj, timeoutMs = 4000) {
    return new Promise((resolve, reject) => {
        const payload = Buffer.from(JSON.stringify(reqObj), 'utf8');
        const frame = Buffer.alloc(4 + payload.length);
        frame.writeUInt32LE(payload.length, 0);
        payload.copy(frame, 4);

        const sock = net.createConnection({ host: JIOPAD_HOST, port: JIOPAD_PORT });
        const chunks = [];
        let expectedLen = null;
        let settled = false;

        const done = (err, val) => {
            if (settled) return;
            settled = true;
            sock.destroy();
            if (err) reject(err);
            else resolve(val);
        };

        sock.setTimeout(timeoutMs, () => done(new Error('jiopad wRPC timeout')));
        sock.on('error', (err) => done(err));
        sock.on('connect', () => sock.write(frame));
        sock.on('data', (chunk) => {
            chunks.push(chunk);
            const buf = Buffer.concat(chunks);
            if (expectedLen === null && buf.length >= 4) {
                expectedLen = buf.readUInt32LE(0);
            }
            if (expectedLen !== null && buf.length >= 4 + expectedLen) {
                try {
                    const jsonStr = buf.subarray(4, 4 + expectedLen).toString('utf8');
                    const parsed = JSON.parse(jsonStr);
                    if (parsed && parsed.Error) {
                        done(new Error(parsed.Error));
                    } else {
                        done(null, parsed);
                    }
                } catch (e) {
                    done(e);
                }
            }
        });
    });
}

function spkToAddress(spkHex) {
    if (!spkHex) return '';
    const prefix = (state.networkName || '').includes('mainnet') ? 'jio:' : 'jiotest:';
    if (spkHex.length === 64) {
        return `${prefix}02${spkHex}`;
    }
    if (
        spkHex.length === 66 &&
        (spkHex.startsWith('00') || spkHex.startsWith('02') || spkHex.startsWith('08'))
    ) {
        return `${prefix}${spkHex}`;
    }
    return `${prefix}02${spkHex}`;
}

function decodeMinerInfoFromPayload(payloadHex) {
    if (!payloadHex) return '';
    const bytes = hexToByteArray(payloadHex);
    // Extract longest printable ASCII run (e.g. miner tag in coinbase extra_data)
    let best = '';
    let cur = '';
    for (const b of bytes) {
        if (b >= 32 && b <= 126) {
            cur += String.fromCharCode(b);
            if (cur.length > best.length) best = cur;
        } else {
            cur = '';
        }
    }
    return best.trim().length >= 3 ? best.trim() : '';
}

function calcTxComputeMass(inputs, outputs, payloadHex) {
    const payloadLen = payloadHex ? Math.floor(payloadHex.length / 2) : 0;
    let size = 62 + payloadLen;
    let spkBytesMass = 0;
    let sigOpMass = 0;
    for (const inp of inputs) {
        const sigLen = inp.signature_script ? Math.floor(inp.signature_script.length / 2) : 0;
        size += 36 + 8 + sigLen + 8 + 1;
        sigOpMass += Number(inp.sig_op_count || 0) * 1000;
    }
    for (const out of outputs) {
        const spkLen = out.script_public_key ? Math.floor(out.script_public_key.length / 2) : 0;
        size += 8 + 2 + 8 + spkLen;
        spkBytesMass += (spkLen + 2) * 10;
    }
    return size + spkBytesMass + sigOpMass;
}

function formatTransactionForRest(t, blockHash, blockTime, blueScore) {
    const txId = toHex(t.id);
    const inputs = (t.inputs || []).map((inp) => {
        const prevTxId = toHex(inp.previousOutpoint && inp.previousOutpoint.transactionId);
        const prevIdx = inp.previousOutpoint ? inp.previousOutpoint.index : 0;
        return {
            previous_outpoint_hash: prevTxId,
            previous_outpoint_index: prevIdx,
            previousOutpoint: {
                transactionId: prevTxId,
                index: prevIdx,
            },
            signature_script: toHex(inp.signatureScript),
            sig_op_count: inp.sigOpCount || 0,
        };
    });
    const outputs = (t.outputs || []).map((out, idx) => {
        const spkHex = toHex(out.scriptPublicKey && out.scriptPublicKey.script);
        const addr = spkToAddress(spkHex) || 'coinbase';
        return {
            index: idx,
            amount: out.value || 0,
            script_public_key: spkHex,
            script_public_key_type: 'pubkey',
            script_public_key_address: addr,
            verboseData: {
                scriptPublicKeyAddress: addr,
                scriptPublicKeyType: 'pubkey',
            },
        };
    });
    const payloadHex = toHex(t.payload);
    const mass = calcTxComputeMass(inputs, outputs, payloadHex);
    return {
        transaction_id: txId,
        hash: txId,
        mass,
        inputs,
        outputs,
        subnetwork_id: toHex(t.subnetworkId),
        payload: payloadHex,
        block_hash: blockHash ? [blockHash] : [],
        block_time: blockTime || 0,
        is_accepted: true,
        accepting_block_hash: blockHash || '',
        accepting_block_time: blockTime || 0,
        accepting_block_blue_score: blueScore || 0,
        verboseData: {
            transactionId: txId,
            blockHash: blockHash || '',
            blockTime: blockTime || 0,
        },
    };
}

function formatBlockForRest(block, virtualDaaScore, verboseData) {
    const h = block.header || {};
    const hash = toHex(h.hash);
    const parentHashes = ((h.parentsByLevel && h.parentsByLevel[0]) || []).map(toHex);
    const txs = (block.transactions || []).map((t) =>
        formatTransactionForRest(t, hash, h.timestamp || 0, h.blueScore || 0)
    );
    const coinbaseTx = txs.find((t) => !t.inputs || t.inputs.length === 0);
    const minerAddress =
        (coinbaseTx &&
            coinbaseTx.outputs &&
            coinbaseTx.outputs[0] &&
            coinbaseTx.outputs[0].script_public_key_address) ||
        '';
    const minerInfo =
        (coinbaseTx && decodeMinerInfoFromPayload(coinbaseTx.payload)) ||
        (minerAddress ? 'Coinbase' : '');

    return {
        header: {
            version: h.version ?? 1,
            hashMerkleRoot: toHex(h.hashMerkleRoot),
            acceptedIdMerkleRoot: toHex(h.acceptedIdMerkleRoot),
            utxoCommitment: toHex(h.utxoCommitment),
            timestamp: String(h.timestamp || 0),
            bits: h.bits || 0,
            nonce: String(h.nonce || 0),
            daaScore: String(h.daaScore || 0),
            blueWork: String(h.blueWork || '0'),
            parents: [{ parentHashes }],
            blueScore: String(h.blueScore || 0),
            pruningPoint: toHex(h.pruningPoint),
        },
        transactions: txs,
        extra: {
            minerAddress,
            minerInfo,
        },
        verboseData: {
            hash,
            difficulty: compactBitsToDifficulty(h.bits || 0),
            selectedParentHash: (verboseData && toHex(verboseData.selected_parent_hash)) || parentHashes[0] || '',
            transactionIds: txs.map((t) => t.transaction_id),
            isHeaderOnly: false,
            blueScore: String(h.blueScore || 0),
            childrenHashes: ((verboseData && verboseData.children_hashes) || []).map(toHex),
            mergeSetBluesHashes: ((verboseData && verboseData.merge_set_blues_hashes) || []).map(toHex),
            mergeSetRedsHashes: ((verboseData && verboseData.merge_set_reds_hashes) || []).map(toHex),
            isChainBlock: verboseData ? Boolean(verboseData.is_chain_block) : true,
            color: 'blue',
            virtualDaaScore: String(virtualDaaScore || h.daaScore || 0),
        },
    };
}

function formatBlockForSocket(block) {
    const h = block.header || {};
    const hash = toHex(h.hash);
    const txs = (block.transactions || []).map((t) => ({
        txId: toHex(t.id),
        outputs: (t.outputs || []).map((out) => [
            spkToAddress(toHex(out.scriptPublicKey && out.scriptPublicKey.script)) || 'jio:coinbase',
            out.value || 0,
        ]),
    }));
    return {
        block_hash: hash,
        timestamp: h.timestamp || Date.now(),
        blueScore: h.blueScore || 0,
        txCount: txs.length,
        txs,
    };
}

let app = express();
app.use(express.json());
app.use((req, res, next) => {
    res.setHeader('Access-Control-Allow-Origin', '*');
    res.setHeader('Access-Control-Allow-Headers', '*');
    next();
});

const jgiBuildDir = path.join(__dirname, '..', 'jgi', 'web', 'build');
const jgiMounted = fs.existsSync(jgiBuildDir);
if (jgiMounted) {
    app.use('/jgi', express.static(jgiBuildDir));
}
app.use(express.static(path.join(__dirname, 'build')));

// Persistent numeric IDs for JGI blocks
let nextJgiBlockId = 1;
const hashToJgiId = new Map();
const jgiIdToHash = new Map();

function getOrAssignJgiId(hash) {
    if (!hash) return null;
    if (!hashToJgiId.has(hash)) {
        const id = nextJgiBlockId++;
        hashToJgiId.set(hash, id);
        jgiIdToHash.set(id, hash);
    }
    return hashToJgiId.get(hash);
}

let state = {
    connected: false,
    networkName: '',
    serverVersion: '',
    p2pId: '',
    isSynced: false,
    isUtxoIndexed: false,
    mempoolSize: 0,
    virtualDaaScore: 0,
    difficultyBits: 0,
    difficulty: 0,
    hashrateThs: 0,
    maxHashrateThs: 0,
    maxHashrateTimestamp: 0,
    bps: 0,
    circulatingSompi: null,
    maxSompi: null,
    blockRewardSompi: null,
    feeEstimate: null,
    tipHashes: [],
    pruningPointHash: '',
    sink: '',
    socketBlocks: [],
    socketBlocksByHash: new Map(),
    emittedBlockHashes: new Set(),
    restBlocksByHash: new Map(),
    rawBlocksByHash: new Map(),
    txsById: new Map(),
    daaHistory: [],
    lastTipHash: '',
    lastDaaScore: -1,
    lastMempoolSize: -1,
};

function buildJgiGraph(startHeight, endHeight) {
    const fetchStart = Math.max(0, startHeight - 1);
    const selected = [];
    for (const blk of state.rawBlocksByHash.values()) {
        const h = Number(blk.daaScore || 0);
        if (h >= fetchStart && h <= endHeight) {
            selected.push(blk);
        }
    }
    selected.sort((a, b) => a.daaScore - b.daaScore || getOrAssignJgiId(a.hash) - getOrAssignJgiId(b.hash));

    // Compute virtual selected parent chain from sink or first tip
    const chainSet = new Set();
    let cursor = state.sink || state.tipHashes[0] || '';
    for (let i = 0; i < MAX_CACHED_BLOCKS && cursor; i++) {
        if (chainSet.has(cursor)) break;
        chainSet.add(cursor);
        const curBlk = state.rawBlocksByHash.get(cursor);
        cursor = curBlk && curBlk.parents[0] ? curBlk.parents[0] : '';
    }

    const byHeight = new Map();
    for (const blk of selected) {
        if (!byHeight.has(blk.daaScore)) byHeight.set(blk.daaScore, []);
        byHeight.get(blk.daaScore).push(blk);
    }

    const heightGroups = [];
    const blockIndexMap = new Map();
    for (const [height, list] of [...byHeight.entries()].sort((a, b) => a[0] - b[0])) {
        list.sort((a, b) => getOrAssignJgiId(a.hash) - getOrAssignJgiId(b.hash));
        heightGroups.push({ height, size: list.length });
        list.forEach((blk, idx) => {
            blockIndexMap.set(blk.hash, { height, heightGroupIndex: idx, id: getOrAssignJgiId(blk.hash) });
        });
    }

    const blocks = [];
    const edges = [];
    for (const blk of selected) {
        const meta = blockIndexMap.get(blk.hash);
        const parentIds = [];
        let selectedParentId = null;

        blk.parents.forEach((pHash, idx) => {
            const pMeta = blockIndexMap.get(pHash);
            if (!pMeta) return;
            parentIds.push(pMeta.id);
            if (idx === 0) selectedParentId = pMeta.id;
            edges.push({
                fromBlockId: meta.id,
                toBlockId: pMeta.id,
                fromHeight: meta.height,
                toHeight: pMeta.height,
                fromHeightGroupIndex: meta.heightGroupIndex,
                toHeightGroupIndex: pMeta.heightGroupIndex,
            });
        });

        blocks.push({
            id: meta.id,
            blockHash: blk.hash,
            timestamp: blk.timestamp,
            parentIds,
            height: meta.height,
            daaScore: blk.daaScore,
            heightGroupIndex: meta.heightGroupIndex,
            selectedParentId,
            color: 'blue',
            isInVirtualSelectedParentChain: chainSet.has(blk.hash),
            mergeSetRedIds: [],
            mergeSetBlueIds: selectedParentId ? [selectedParentId] : [],
        });
    }

    return { blocks, edges, heightGroups };
}

// ---------------------------------------------------------------------------
// JGI Visualizer API endpoints
// ---------------------------------------------------------------------------
app.get('/appConfig', (req, res) => {
    res.json({
        jiopadVersion: state.serverVersion,
        processingVersion: '0.1.0',
        network: state.networkName,
        apiVersion: '0.1.0',
    });
});

app.get('/head', (req, res) => {
    const diff = Math.max(10, parseInt(req.query.heightDifference || '40', 10) || 40);
    const maxAllowed = state.virtualDaaScore > 0 ? state.virtualDaaScore : Number.MAX_SAFE_INTEGER;
    let endHeight = 0;
    for (const blk of state.rawBlocksByHash.values()) {
        if (blk.daaScore <= maxAllowed && blk.daaScore > endHeight) {
            endHeight = blk.daaScore;
        }
    }
    if (endHeight === 0) endHeight = state.virtualDaaScore;
    const startHeight = Math.max(0, endHeight - diff * 2);
    res.json(buildJgiGraph(startHeight, endHeight));
});

app.get('/blocksBetweenHeights', (req, res) => {
    const startHeight = Math.max(0, parseInt(req.query.startHeight || '0', 10) || 0);
    const endHeight = Math.max(startHeight, parseInt(req.query.endHeight || String(state.virtualDaaScore), 10) || state.virtualDaaScore);
    res.json(buildJgiGraph(startHeight, endHeight));
});

app.get('/blockHash', async (req, res) => {
    const hash = String(req.query.blockHash || '').trim().toLowerCase();
    const diff = Math.max(10, parseInt(req.query.heightDifference || '40', 10) || 40);
    let blk = state.rawBlocksByHash.get(hash);
    if (!blk && /^[0-9a-f]{64}$/.test(hash)) {
        try {
            const resp = await wrpcCall({
                GetBlock: { hash: hexToByteArray(hash), include_transactions: true },
            });
            const raw = resp && resp.GetBlock && resp.GetBlock.block;
            if (raw && raw.header) {
                blk = {
                    hash,
                    daaScore: Number(raw.header.daaScore || 0),
                    timestamp: Number(raw.header.timestamp || Date.now()),
                    parents: ((raw.header.parentsByLevel && raw.header.parentsByLevel[0]) || []).map(toHex),
                };
                state.rawBlocksByHash.set(hash, blk);
            }
        } catch (_) {}
    }
    const center = blk ? blk.daaScore : state.virtualDaaScore;
    const startHeight = Math.max(0, center - Math.floor(diff / 2));
    res.json(buildJgiGraph(startHeight, startHeight + diff));
});

app.get('/blockDAAScore', (req, res) => {
    const score = Math.max(0, parseInt(req.query.blockDAAScore || String(state.virtualDaaScore), 10) || 0);
    const diff = Math.max(10, parseInt(req.query.heightDifference || '40', 10) || 40);
    const startHeight = Math.max(0, score - Math.floor(diff / 2));
    res.json(buildJgiGraph(startHeight, startHeight + diff));
});

app.get('/blockHashesByIds', (req, res) => {
    const raw = String(req.query.blockIds || '');
    const ids = raw
        .split(',')
        .map((s) => parseInt(s.trim(), 10))
        .filter((n) => !Number.isNaN(n));
    const result = ids
        .map((id) => ({ id, hash: jgiIdToHash.get(id) || '' }))
        .filter((x) => x.hash);
    res.json(result);
});

// ---------------------------------------------------------------------------
// JioScan Explorer REST API endpoints
// ---------------------------------------------------------------------------
app.get('/healthz', (req, res) => {
    res.json({
        ok: true,
        jgiMounted,
        jiopadConnected: state.connected,
        virtualDaaScore: state.virtualDaaScore,
        cachedBlocks: state.rawBlocksByHash.size,
        bps: Number(state.bps.toFixed(2)),
    });
});

app.get('/info/blockdag', (req, res) => {
    res.json({
        networkName: state.networkName,
        blockCount: String(state.virtualDaaScore),
        headerCount: String(state.virtualDaaScore),
        tipHashes: state.tipHashes,
        difficulty: state.difficulty,
        pastMedianTime: String(Date.now()),
        virtualParentHashes: state.tipHashes,
        pruningPointHash: state.pruningPointHash,
        virtualDaaScore: String(state.virtualDaaScore),
        sink: state.sink,
    });
});

app.get('/info/jiopad', (req, res) => {
    res.json({
        p2pId: state.p2pId,
        mempoolSize: String(state.mempoolSize),
        serverVersion: state.serverVersion,
        isUtxoIndexed: state.isUtxoIndexed,
        isSynced: state.isSynced,
    });
});

app.get('/info/hashrate', (req, res) => {
    res.json({ hashrate: state.hashrateThs });
});

app.get('/info/hashrate/max', (req, res) => {
    res.json({
        hashrate: state.maxHashrateThs,
        blockheader: { timestamp: state.maxHashrateTimestamp },
    });
});

function extractCoinbaseSompi(blk) {
    if (!blk || !Array.isArray(blk.transactions)) return null;
    for (const tx of blk.transactions) {
        if (!tx.inputs || tx.inputs.length === 0) {
            return (tx.outputs || []).reduce((acc, out) => acc + Number(out.value || 0), 0);
        }
    }
    return null;
}

app.get('/info/fee-estimate', async (req, res) => {
    try {
        const resp = await wrpcCall('GetFeeEstimate');
        const est = resp && resp.GetFeeEstimate && resp.GetFeeEstimate.estimate;
        if (est) {
            state.feeEstimate = {
                priorityBucket: {
                    feerate: est.priority_bucket.feerate,
                    estimatedSeconds: est.priority_bucket.estimated_seconds,
                },
                normalBuckets: (est.normal_buckets || []).map((b) => ({
                    feerate: b.feerate,
                    estimatedSeconds: b.estimated_seconds,
                })),
                lowBuckets: (est.low_buckets || []).map((b) => ({
                    feerate: b.feerate,
                    estimatedSeconds: b.estimated_seconds,
                })),
            };
            return res.json(state.feeEstimate);
        }
    } catch (_) {}
    if (state.feeEstimate) {
        return res.json(state.feeEstimate);
    }
    return res.status(503).json({ error: 'jiopad fee estimate unavailable' });
});

app.get('/info/coinsupply', async (req, res) => {
    try {
        const resp = await wrpcCall('GetCoinSupply');
        const cs = resp && resp.GetCoinSupply;
        if (cs) {
            state.circulatingSompi = String(cs.circulating_sompi);
            state.maxSompi = String(cs.max_sompi);
            return res.json({
                circulatingSupply: state.circulatingSompi,
                maxSupply: state.maxSompi,
            });
        }
    } catch (_) {}
    if (state.circulatingSompi !== null && state.maxSompi !== null) {
        return res.json({
            circulatingSupply: state.circulatingSompi,
            maxSupply: state.maxSompi,
        });
    }
    return res.status(503).json({ error: 'jiopad coin supply unavailable' });
});

app.get('/info/blockreward', async (req, res) => {
    try {
        const resp = await wrpcCall('GetBlockReward');
        const br = resp && resp.GetBlockReward;
        if (br && br.block_reward_sompi != null) {
            state.blockRewardSompi = Number(br.block_reward_sompi);
            return res.json({
                blockreward: state.blockRewardSompi / SOMPI_PER_JIO,
                blockrewardSompi: String(state.blockRewardSompi),
                daaScore: br.daa_score,
            });
        }
    } catch (_) {}
    if (state.blockRewardSompi !== null) {
        return res.json({
            blockreward: state.blockRewardSompi / SOMPI_PER_JIO,
            blockrewardSompi: String(state.blockRewardSompi),
        });
    }
    return res.status(503).json({ error: 'jiopad block reward unavailable' });
});

app.get('/info/halving', async (req, res) => {
    try {
        const resp = await wrpcCall('GetHalving');
        const h = resp && resp.GetHalving;
        if (h) {
            return res.json({
                nextHalvingDaaScore: h.next_halving_daa_score,
                nextHalvingTimestamp: h.next_halving_timestamp,
                nextHalvingDate: h.next_halving_timestamp
                    ? new Date(Number(h.next_halving_timestamp) * 1000).toISOString()
                    : null,
                nextHalvingAmount: Number(h.next_halving_amount_sompi || 0) / SOMPI_PER_JIO,
            });
        }
    } catch (_) {}
    const currentReward = state.blockRewardSompi !== null ? state.blockRewardSompi / SOMPI_PER_JIO : null;
    res.json({
        nextHalvingTimestamp: null,
        nextHalvingDate: null,
        nextHalvingAmount: currentReward !== null ? currentReward / 2 : null,
    });
});

app.get('/info/market-data', (req, res) => {
    res.json({ current_price: { usd: 0 } });
});

app.get('/blocks/:hash', async (req, res) => {
    if (req.headers.accept && req.headers.accept.includes('text/html') && !req.query.includeColor) {
        return res.sendFile(path.join(__dirname, 'build', 'index.html'));
    }
    const hash = (req.params.hash || '').trim();
    if (state.restBlocksByHash.has(hash)) {
        return res.json(state.restBlocksByHash.get(hash));
    }
    if (!/^[0-9a-fA-F]{64}$/.test(hash)) {
        return res.status(404).json({ detail: 'Block not found' });
    }
    try {
        const resp = await wrpcCall({
            GetBlock: { hash: hexToByteArray(hash), include_transactions: true },
        });
        const blk = resp && resp.GetBlock && resp.GetBlock.block;
        const verbose = resp && resp.GetBlock && resp.GetBlock.verbose_data;
        if (!blk) {
            return res.status(404).json({ detail: 'Block not found' });
        }
        const formatted = formatBlockForRest(blk, state.virtualDaaScore, verbose);
        state.restBlocksByHash.set(hash, formatted);
        return res.json(formatted);
    } catch (_) {
        return res.status(404).json({ detail: 'Block not found' });
    }
});

app.get('/transactions/:hash', async (req, res) => {
    if (req.headers.accept && req.headers.accept.includes('text/html')) {
        return res.sendFile(path.join(__dirname, 'build', 'index.html'));
    }
    const hash = (req.params.hash || '').trim();
    if (state.txsById.has(hash)) {
        return res.json(state.txsById.get(hash));
    }
    const blockHash = String(req.query.blockHash || '').trim();
    if (/^[0-9a-fA-F]{64}$/.test(blockHash)) {
        try {
            const resp = await wrpcCall({
                GetBlock: { hash: hexToByteArray(blockHash), include_transactions: true },
            });
            const blk = resp && resp.GetBlock && resp.GetBlock.block;
            if (blk) {
                const formatted = formatBlockForRest(blk, state.virtualDaaScore);
                state.restBlocksByHash.set(blockHash, formatted);
                for (const tx of formatted.transactions) {
                    state.txsById.set(tx.transaction_id, tx);
                }
                if (state.txsById.has(hash)) {
                    return res.json(state.txsById.get(hash));
                }
            }
        } catch (_) {}
    }
    if (/^[0-9a-fA-F]{64}$/.test(hash)) {
        try {
            const resp = await wrpcCall({
                GetTransaction: { transaction_id: hexToByteArray(hash) },
            });
            const gt = resp && resp.GetTransaction;
            if (gt && gt.transaction) {
                const bh = gt.block_hash ? toHex(gt.block_hash) : '';
                const formattedTx = formatTransactionForRest(
                    gt.transaction,
                    bh,
                    0,
                    gt.block_daa_score || 0
                );
                formattedTx.is_accepted = !gt.is_in_mempool;
                state.txsById.set(formattedTx.transaction_id, formattedTx);
                return res.json(formattedTx);
            }
        } catch (_) {}
    }
    return res.status(404).json({ detail: 'Transaction not found' });
});

app.post('/transactions/search', (req, res) => {
    const ids = (req.body && req.body.transactionIds) || [];
    const found = ids.map((id) => state.txsById.get(id)).filter(Boolean);
    res.json(found);
});

app.get('/addresses/:addr/balance', async (req, res) => {
    try {
        const resp = await wrpcCall({
            GetBalancesByAddresses: { addresses: [req.params.addr] },
        });
        const entries =
            (resp && resp.GetBalancesByAddresses && resp.GetBalancesByAddresses.entries) || [];
        const balance = entries[0] ? entries[0].balance : 0;
        res.json({ balance });
    } catch (e) {
        res.json({ balance: 0, error: e.message });
    }
});

function findCachedTxsForAddress(addr) {
    const out = [];
    for (const tx of state.txsById.values()) {
        const matchesOutput = (tx.outputs || []).some((o) => o.script_public_key_address === addr);
        const matchesInput = (tx.inputs || []).some((inp) => {
            const prev = state.txsById.get(inp.previous_outpoint_hash);
            if (!prev) return false;
            const prevOut = (prev.outputs || []).find((o) => o.index === inp.previous_outpoint_index);
            return prevOut && prevOut.script_public_key_address === addr;
        });
        if (matchesOutput || matchesInput) {
            out.push(tx);
        }
    }
    out.sort((a, b) => Number(b.block_time || 0) - Number(a.block_time || 0));
    return out;
}

app.get('/addresses/:addr/transactions-count', async (req, res) => {
    const addr = req.params.addr;
    try {
        const resp = await wrpcCall({
            GetTransactionsByAddresses: { addresses: [addr], limit: 1, offset: 0 },
        });
        const total =
            (resp && resp.GetTransactionsByAddresses && resp.GetTransactionsByAddresses.total_count) || 0;
        if (total > 0) {
            return res.json({ total });
        }
    } catch (_) {}
    return res.json({ total: findCachedTxsForAddress(addr).length });
});

app.get('/addresses/:addr/utxos', async (req, res) => {
    try {
        const resp = await wrpcCall({
            GetUtxosByAddresses: { addresses: [req.params.addr] },
        });
        const entries =
            (resp && resp.GetUtxosByAddresses && resp.GetUtxosByAddresses.entries) || [];
        return res.json(
            entries.map((e) => ({
                address: e.address,
                outpoint: {
                    transactionId: toHex(
                        e.outpoint && (e.outpoint.transaction_id || e.outpoint.transactionId)
                    ),
                    index: e.outpoint ? e.outpoint.index : 0,
                },
                utxoEntry: {
                    amount: String(e.utxo_entry ? e.utxo_entry.amount : 0),
                    scriptPublicKey: {
                        scriptPublicKey: toHex(e.utxo_entry && e.utxo_entry.script_public_key),
                    },
                    blockDaaScore: String(e.utxo_entry ? e.utxo_entry.block_daa_score : 0),
                    isCoinbase: Boolean(e.utxo_entry && e.utxo_entry.is_coinbase),
                },
            }))
        );
    } catch (_) {
        return res.json([]);
    }
});

app.get('/addresses/:addr/name', (req, res) => {
    res.json({ name: null });
});

app.get('/addresses/:addr/full-transactions', async (req, res) => {
    const addr = req.params.addr;
    const limit = Math.min(50, Math.max(1, parseInt(req.query.limit || '20', 10) || 20));
    const offset = Math.max(0, parseInt(req.query.offset || '0', 10) || 0);
    try {
        const resp = await wrpcCall({
            GetTransactionsByAddresses: { addresses: [addr], limit, offset },
        });
        const entries =
            (resp && resp.GetTransactionsByAddresses && resp.GetTransactionsByAddresses.entries) || [];
        const txs = [];
        for (const e of entries) {
            const txId = toHex(e.transaction_id);
            let tx = state.txsById.get(txId);
            if (!tx && e.transaction) {
                const bh = toHex(e.block_hash);
                tx = formatTransactionForRest(e.transaction, bh, e.timestamp || 0, e.block_daa_score || 0);
                state.txsById.set(tx.transaction_id, tx);
            }
            if (tx) {
                txs.push(tx);
            }
        }
        if (txs.length > 0) {
            return res.json(txs);
        }
    } catch (_) {}
    const cached = findCachedTxsForAddress(addr);
    return res.json(cached.slice(offset, offset + limit));
});

app.get('/*', (req, res) => {
    res.sendFile(path.join(__dirname, 'build', 'index.html'), (err) => {
        if (err) {
            console.log(err);
        }
    });
});

const port = process.env.PORT || '8080';
app.set('port', port);
const server = http.createServer(app);

const io = new SocketIOServer(server, {
    path: '/ws/socket.io',
    cors: { origin: '*' },
});

io.on('connection', (socket) => {
    socket.on('last-blocks', () => {
        socket.emit('last-blocks', state.socketBlocks);
    });
    socket.on('join-room', (room) => {
        if (typeof room === 'string') {
            socket.join(room);
            if (room === 'bluescore') {
                socket.emit('bluescore', { blueScore: state.virtualDaaScore });
            } else if (room === 'mempool') {
                socket.emit('mempool', state.mempoolSize);
            }
        }
    });
});

let isPolling = false;

async function pollJiopad() {
    if (isPolling) return;
    isPolling = true;
    try {
        const [infoRes, dagRes, supplyRes, hrRes] = await Promise.allSettled([
            wrpcCall('GetInfo'),
            wrpcCall('GetBlockDagInfo'),
            wrpcCall('GetCoinSupply'),
            wrpcCall({ EstimateNetworkHashesPerSecond: { window_size: 100, start_hash: null } }),
        ]);
        if (infoRes.status !== 'fulfilled' || dagRes.status !== 'fulfilled') {
            throw new Error('jiopad wRPC unreachable');
        }
        const info = (infoRes.value && infoRes.value.GetInfo) || {};
        const dag = (dagRes.value && dagRes.value.GetBlockDagInfo) || {};

        state.connected = true;
        state.networkName = dag.network_name || info.network_name || '';
        state.serverVersion = info.server_version || '';
        state.p2pId = info.p2p_id || '';
        state.isSynced = Boolean(info.is_synced);
        state.isUtxoIndexed = Boolean(info.is_utxo_indexed);
        state.mempoolSize = Number(info.mempool_size || 0);
        if (state.mempoolSize !== state.lastMempoolSize) {
            state.lastMempoolSize = state.mempoolSize;
            io.to('mempool').emit('mempool', state.mempoolSize);
        }
        state.virtualDaaScore = Number(dag.virtual_daa_score || 0);
        state.difficultyBits = Number(dag.difficulty_bits || 0);
        state.difficulty = compactBitsToDifficulty(state.difficultyBits);
        state.tipHashes = (dag.tip_hashes || []).map(toHex);
        state.pruningPointHash = toHex(dag.pruning_point_hash);
        state.sink = toHex(dag.sink);

        if (supplyRes.status === 'fulfilled' && supplyRes.value && supplyRes.value.GetCoinSupply) {
            const cs = supplyRes.value.GetCoinSupply;
            state.circulatingSompi = String(cs.circulating_sompi);
            state.maxSompi = String(cs.max_sompi);
        }

        // If jiopad restarted at a lower DAA score, reset all stale cached state
        if (state.lastDaaScore > 0 && state.virtualDaaScore + 50 < state.lastDaaScore) {
            state.rawBlocksByHash.clear();
            state.restBlocksByHash.clear();
            state.socketBlocksByHash.clear();
            state.txsById.clear();
            state.daaHistory = [];
            state.socketBlocks = [];
            state.emittedBlockHashes.clear();
            state.maxHashrateThs = 0;
            state.circulatingSompi = null;
            state.maxSompi = null;
            state.blockRewardSompi = null;
            state.feeEstimate = null;
            state.lastTipHash = '';
            state.lastDaaScore = -1;
            hashToJgiId.clear();
            jgiIdToHash.clear();
            nextJgiBlockId = 1;
        }

        // Update real-time BPS & hashrate from wRPC EstimateNetworkHashesPerSecond
        const now = Date.now();
        state.daaHistory.push({ ts: now, daa: state.virtualDaaScore });
        state.daaHistory = state.daaHistory.filter((p) => now - p.ts <= 15000);
        if (state.daaHistory.length >= 2) {
            const first = state.daaHistory[0];
            const last = state.daaHistory[state.daaHistory.length - 1];
            const dt = (last.ts - first.ts) / 1000;
            if (dt > 0.2) {
                state.bps = Math.max(0, (last.daa - first.daa) / dt);
            }
        }
        const wrpcHps =
            hrRes.status === 'fulfilled' &&
            hrRes.value &&
            hrRes.value.EstimateNetworkHashesPerSecond
                ? Number(hrRes.value.EstimateNetworkHashesPerSecond.network_hashes_per_second || 0)
                : 0;
        if (wrpcHps > 0) {
            state.hashrateThs = wrpcHps / 1e12;
        } else if (state.bps > 0 && state.difficulty > 0) {
            state.hashrateThs = (state.bps * state.difficulty * 1000) / 1e12;
        }
        if (state.hashrateThs > state.maxHashrateThs) {
            state.maxHashrateThs = state.hashrateThs;
            state.maxHashrateTimestamp = now;
        }

        const tipKey = state.tipHashes.join(',');
        if (state.virtualDaaScore !== state.lastDaaScore || tipKey !== state.lastTipHash) {
            state.lastDaaScore = state.virtualDaaScore;
            state.lastTipHash = tipKey;

            const visited = new Set();
            let frontier = [...(dag.tip_hashes || [])];
            const socketBlocks = [];
            const newlyFetched = [];

            while (frontier.length > 0 && visited.size < BFS_SEED_DEPTH) {
                const nextFrontier = [];
                const toFetch = [];

                for (const rawHash of frontier) {
                    if (visited.size >= BFS_SEED_DEPTH) break;
                    const hexHash = toHex(rawHash);
                    if (!hexHash || visited.has(hexHash)) continue;
                    visited.add(hexHash);

                    const cachedRaw = state.rawBlocksByHash.get(hexHash);
                    if (cachedRaw && state.restBlocksByHash.has(hexHash)) {
                        for (const pHex of cachedRaw.parents) {
                            if (pHex && !visited.has(pHex)) nextFrontier.push(pHex);
                        }
                        if (state.socketBlocksByHash.has(hexHash)) {
                            socketBlocks.push(state.socketBlocksByHash.get(hexHash));
                        }
                    } else {
                        toFetch.push({ rawHash, hexHash });
                    }
                }

                // Fetch uncached blocks in parallel batches of 10
                for (let i = 0; i < toFetch.length; i += 10) {
                    const batch = toFetch.slice(i, i + 10);
                    const results = await Promise.allSettled(
                        batch.map(({ rawHash, hexHash }) =>
                            wrpcCall({
                                GetBlock: {
                                    hash: Array.isArray(rawHash) ? rawHash : hexToByteArray(hexHash),
                                    include_transactions: true,
                                },
                            }).then((bResp) => ({ hexHash, blk: bResp && bResp.GetBlock && bResp.GetBlock.block }))
                        )
                    );
                    for (const res of results) {
                        if (res.status !== 'fulfilled' || !res.value.blk) continue;
                        const { hexHash, blk } = res.value;
                        const parents =
                            (blk.header && blk.header.parentsByLevel && blk.header.parentsByLevel[0]) || [];
                        for (const p of parents) {
                            const pHex = toHex(p);
                            if (pHex && !visited.has(pHex)) nextFrontier.push(p);
                        }

                        state.rawBlocksByHash.set(hexHash, {
                            hash: hexHash,
                            daaScore: Number(blk.header.daaScore || 0),
                            timestamp: Number(blk.header.timestamp || now),
                            parents: parents.map(toHex),
                        });
                        getOrAssignJgiId(hexHash);

                        const sockBlk = formatBlockForSocket(blk);
                        state.socketBlocksByHash.set(hexHash, sockBlk);
                        socketBlocks.push(sockBlk);
                        newlyFetched.push(sockBlk);

                        const restBlk = formatBlockForRest(blk, state.virtualDaaScore);
                        state.restBlocksByHash.set(hexHash, restBlk);
                        for (const tx of restBlk.transactions) {
                            state.txsById.set(tx.transaction_id, tx);
                        }
                        const cbSompi = extractCoinbaseSompi(blk);
                        if (cbSompi !== null && (state.blockRewardSompi === null || (blk.transactions && blk.transactions.length === 1) || hexHash === state.sink)) {
                            state.blockRewardSompi = cbSompi;
                        }
                    }
                }

                frontier = nextFrontier;
            }

            // Trim rawBlocksByHash to prevent unbounded growth
            if (state.rawBlocksByHash.size > MAX_CACHED_BLOCKS * 2) {
                const sortedKeys = [...state.rawBlocksByHash.values()]
                    .sort((a, b) => b.daaScore - a.daaScore)
                    .slice(0, MAX_CACHED_BLOCKS)
                    .map((b) => b.hash);
                const keep = new Set(sortedKeys);
                for (const k of state.rawBlocksByHash.keys()) {
                    if (!keep.has(k)) state.rawBlocksByHash.delete(k);
                }
            }

            if (socketBlocks.length > 0) {
                socketBlocks.sort((a, b) => b.blueScore - a.blueScore);
                const top20 = socketBlocks.slice(0, 20);
                const wasEmpty = state.socketBlocks.length === 0;
                state.socketBlocks = top20;
                if (wasEmpty) {
                    io.to('blocks').emit('last-blocks', top20);
                }
                const toEmit = (newlyFetched.length > 0 ? newlyFetched : top20)
                    .slice()
                    .sort((a, b) => a.blueScore - b.blueScore)
                    .filter((b) => !state.emittedBlockHashes.has(b.block_hash));
                for (const b of toEmit) {
                    state.emittedBlockHashes.add(b.block_hash);
                    io.to('blocks').emit('new-block', b);
                }
                if (state.emittedBlockHashes.size > 2000) {
                    state.emittedBlockHashes = new Set(top20.map((b) => b.block_hash));
                }
            }
            io.to('bluescore').emit('bluescore', { blueScore: state.virtualDaaScore });
        }
    } catch (_) {
        state.connected = false;
    } finally {
        isPolling = false;
    }
}

setInterval(pollJiopad, POLL_MS);
pollJiopad();

server.listen(port, () => {
    console.log(
        `Running on localhost:${port} (jiopad wRPC=${JIOPAD_HOST}:${JIOPAD_PORT}, jgiMounted=${jgiMounted})`
    );
});
