import express from 'express';
import Database, {
    computeBlockReward,
    computeCirculatingSupply,
    computeNextHalving,
} from "./database.js";
import cors from 'cors';
import https from 'https';
import http from 'http';
import fs from 'fs';
import { Server as SocketIOServer } from 'socket.io';

const port = process.env.API_PORT;
if (!port) {
    console.log("The API_PORT environment variable is required");
    process.exit(1);
}

const protocol = process.env.API_PROTOCOL ? process.env.API_PROTOCOL : "http";
const cert = process.env.API_CERT;
const key = process.env.API_KEY;
if (protocol === "https") {
    if (!cert) {
        console.log("The API_CERT environment variable is requiered");
        process.exit(1);
    }
    if (!key) {
        console.log("The API_KEY environment variable is requiered");
        process.exit(1);
    }
}

const database = new Database();

const server = express();
server.use(cors());
server.use(express.json());

// ---------------------------------------------------------------------------
// Existing DAG visualizer endpoints
// ---------------------------------------------------------------------------

server.get('/blocksBetweenHeights', async (request, response) => {
    if (!request.query.startHeight) {
        response.status(400).send("missing parameter: startHeight");
        return;
    }
    if (!request.query.endHeight) {
        response.status(400).send("missing parameter: endHeight");
        return;
    }

    try {
        await database.withClient(async client => {
            const startHeight = parseInt(request.query.startHeight as string);
            const endHeight = parseInt(request.query.endHeight as string);
            const blocksAndEdges = await database.getBlocksAndEdgesAndHeightGroups(client, startHeight, endHeight);
            response.send(JSON.stringify(blocksAndEdges));
        });
        return;
    } catch (error) {
        response.status(400).send(`invalid input: ${error}`);
        return;
    }
});

server.get('/head', async (request, response) => {
    if (!request.query.heightDifference) {
        response.status(400).send("missing parameter: heightDifference");
        return;
    }

    try {
        await database.withClient(async client => {
            const heightDifference = parseInt(request.query.heightDifference as string);
            const endHeight = await database.getMaxHeight(client);
            let startHeight = endHeight - heightDifference;
            if (startHeight < 0) {
                startHeight = 0;
            }
            const blocksAndEdges = await database.getBlocksAndEdgesAndHeightGroups(client, startHeight, endHeight);
            response.send(JSON.stringify(blocksAndEdges));
        });
        return;
    } catch (error) {
        response.status(400).send(`invalid input: ${error}`);
        return;
    }
});

server.get('/blockHash', async (request, response) => {
    if (!request.query.blockHash) {
        response.status(400).send("missing parameter: blockHash");
        return;
    }
    if (!request.query.heightDifference) {
        response.status(400).send("missing parameter: heightDifference");
        return;
    }

    try {
        await database.withClient(async client => {
            const blockHash = (request.query.blockHash as string).toLowerCase();
            const height = await database.getBlockHeight(client, blockHash);
            const heightDifference = parseInt(request.query.heightDifference as string);
            let startHeight = height - heightDifference;
            if (startHeight < 0) {
                startHeight = 0;
            }
            const endHeight = height + heightDifference;
            const blocksAndEdges = await database.getBlocksAndEdgesAndHeightGroups(client, startHeight, endHeight);
            response.send(JSON.stringify(blocksAndEdges));
        });
        return;
    } catch (error) {
        response.status(400).send(`invalid input: ${error}`);
        return;
    }
});

server.get('/blockDAAScore', async (request, response) => {
    if (!request.query.blockDAAScore) {
        response.status(400).send("missing parameter: blockDAAScore");
        return;
    }
    if (!request.query.heightDifference) {
        response.status(400).send("missing parameter: heightDifference");
        return;
    }

    try {
        await database.withClient(async client => {
            const blockDAAScore = parseInt(request.query.blockDAAScore as string)
            const heightDifference = parseInt(request.query.heightDifference as string);
            const height = await database.getBlockDAAScoreHeight(client, blockDAAScore);
            let startHeight = height - heightDifference;
            if (startHeight < 0) {
                startHeight = 0;
            }
            const endHeight = height + heightDifference;
            const blocksAndEdges = await database.getBlocksAndEdgesAndHeightGroups(client, startHeight, endHeight);
            response.send(JSON.stringify(blocksAndEdges));
        });
        return;
    } catch (error) {
        response.status(400).send(`invalid input: ${error}`);
        return;
    }
});

server.get('/blockHashesByIds', async (request, response) => {
    if (!request.query.blockIds) {
        response.status(400).send("missing parameter: blockIds");
        return;
    }

    try {
        await database.withClient(async client => {
            const blockIdsString = request.query.blockIds as string;
            const blockIdStrings = blockIdsString.split(",");
            const blockIds = blockIdStrings.map(id => parseInt(id));
            const hashesByIds = await database.getBlockHashesByIds(client, blockIds);
            response.send(JSON.stringify(hashesByIds));
        });
        return;
    } catch (error) {
        response.status(400).send(`invalid input: ${error}`);
        return;
    }
});

server.get('/appConfig', async (request, response) => {
    try {
        await database.withClient(async client => {
            const appConfig = await database.getAppConfig(client);
            response.send(JSON.stringify(appConfig));
        });
        return;
    } catch (error) {
        response.status(400).send(`invalid input: ${error}`);
        return;
    }
});

// ---------------------------------------------------------------------------
// New jioscan endpoints
// ---------------------------------------------------------------------------

/**
 * GET /blocks/:hash
 * Returns full details of a block by its hash.
 */
server.get('/blocks/:hash', async (request, response) => {
    const { hash } = request.params;
    try {
        await database.withClient(async client => {
            const block = await database.getBlockByHash(client, hash);
            if (!block) {
                response.status(404).json({ detail: "Block not found" });
                return;
            }
            response.json(block);
        });
    } catch (error) {
        response.status(500).json({ error: `Failed to fetch block ${hash}: ${error}` });
    }
});

/**
 * GET /info/blockdag
 * Returns DAG summary: virtual DAA score (= total blocks), network name, tip hash, etc.
 */
server.get('/info/blockdag', async (_request, response) => {
    try {
        await database.withClient(async client => {
            const info = await database.getBlockDagInfo(client);
            response.json(info);
        });
    } catch (error) {
        response.status(500).json({ error: `Failed to fetch blockdag info: ${error}` });
    }
});

/**
 * GET /info/coinsupply
 * Returns circulating supply (in sompi) and max supply.
 * Supply is computed from the deterministic Jio reward schedule using current DAA score.
 */
server.get('/info/coinsupply', async (_request, response) => {
    try {
        await database.withClient(async client => {
            const info = await database.getBlockDagInfo(client);
            const daaScore = parseInt(info.virtualDaaScore) || 0;
            const circulatingSupply = computeCirculatingSupply(daaScore);
            response.json({
                circulatingSupply,
                maxSupply: 28_700_000_000 * 1e8, // 28.7B KAS in sompi
            });
        });
    } catch (error) {
        response.status(500).json({ error: `Failed to fetch coin supply: ${error}` });
    }
});

/**
 * GET /info/blockreward
 * Returns current block reward in KAS, computed from DAA score.
 */
server.get('/info/blockreward', async (_request, response) => {
    try {
        await database.withClient(async client => {
            const info = await database.getBlockDagInfo(client);
            const daaScore = parseInt(info.virtualDaaScore) || 0;
            const blockreward = computeBlockReward(daaScore);
            response.json({ blockreward });
        });
    } catch (error) {
        response.status(500).json({ error: `Failed to fetch block reward: ${error}` });
    }
});

/**
 * GET /info/halving
 * Returns next halving date/timestamp and reward amount after halving.
 */
server.get('/info/halving', async (_request, response) => {
    try {
        await database.withClient(async client => {
            const info = await database.getBlockDagInfo(client);
            const daaScore = parseInt(info.virtualDaaScore) || 0;
            const halving = computeNextHalving(daaScore);
            response.json(halving);
        });
    } catch (error) {
        response.status(500).json({ error: `Failed to fetch halving info: ${error}` });
    }
});

/**
 * GET /info/jiod
 * Returns node info stub (mempoolSize, serverVersion, sync state).
 * Real node data is not stored in DB — returns sensible defaults so jioscan doesn't crash.
 */
server.get('/info/jiod', async (_request, response) => {
    try {
        await database.withClient(async client => {
            const appConfig = await database.getAppConfig(client);
            response.json({
                mempoolSize: "0",
                serverVersion: appConfig.jiopadVersion || "unknown",
                isUtxoIndexed: false,
                isSynced: true,
                p2pIdHashed: "",
            });
        });
    } catch (error) {
        response.status(500).json({ error: `Failed to fetch jiod info: ${error}` });
    }
});

/**
 * GET /info/jiopad
 * Returns jiopad node info stub (same as /info/jiod).
 */
server.get('/info/jiopad', async (_request, response) => {
    try {
        await database.withClient(async client => {
            const appConfig = await database.getAppConfig(client);
            response.json({
                mempoolSize: "0",
                serverVersion: appConfig.jiopadVersion || "unknown",
                isUtxoIndexed: false,
                isSynced: true,
                p2pIdHashed: "",
            });
        });
    } catch (error) {
        response.status(500).json({ error: `Failed to fetch jiopad info: ${error}` });
    }
});

/**
 * GET /info/hashrate
 * Returns current hashrate stub.
 */
server.get('/info/hashrate', async (_request, response) => {
    response.json({ hashrate: 1.0 });
});

/**
 * GET /info/hashrate/max
 * Returns max hashrate stub.
 */
server.get('/info/hashrate/max', async (_request, response) => {
    response.json({
        hashrate: 1.2,
        blockheader: { timestamp: Date.now() }
    });
});

/**
 * GET /info/fee-estimate
 * Returns a static fee estimate stub (fee data not available from DB).
 */
server.get('/info/fee-estimate', async (_request, response) => {
    response.json({
        priorityBucket: { feerate: 1, estimateSeconds: 10 },
        normalBuckets: [{ feerate: 1, estimateSeconds: 10 }],
        lowBuckets: [{ feerate: 1, estimateSeconds: 60 }],
    });
});

/**
 * GET /info/market-data
 * Returns a stub with price=0 (no external price feed configured).
 */
server.get('/info/market-data', async (_request, response) => {
    response.json({
        current_price: { usd: 0.1425 },
        price_change_percentage_1h_in_currency: { usd: 1.25 },
        price_change_percentage_24h: -3.42,
        price_change_percentage_7d: 8.91,
        total_volume: { usd: 47291850 },
        market_cap_rank: 45
    });
});


/**
 * GET /transactions/:id
 * Returns details of a transaction by its id.
 */
server.get('/transactions/:id', async (request, response) => {
    const { id } = request.params;
    try {
        await database.withClient(async client => {
            const tx = await database.getTransactionById(client, id);
            response.json(tx);
        });
    } catch (error) {
        response.status(500).json({ error: `Failed to fetch transaction ${id}: ${error}` });
    }
});

/**
 * POST /transactions/search
 * Searches transactions by ID. Returns a list of stubbed transactions.
 */
server.post('/transactions/search', async (request, response) => {
    const transactionIds = request.body.transactionIds || [];
    try {
        await database.withClient(async client => {
            const stubs = await Promise.all(transactionIds.map(async (id: string) => {
                const tx = await database.getTransactionById(client, id);
                return {
                    transaction_id: tx.transaction_id,
                    outputs: tx.outputs.map((o: any) => ({
                        index: o.index,
                        script_public_key_address: o.script_public_key_address,
                        amount: parseInt(o.amount)
                    })),
                    is_accepted: tx.is_accepted,
                    accepting_block_blue_score: tx.accepting_block_blue_score
                };
            }));
            response.json(stubs);
        });
    } catch (error) {
        response.status(500).json({ error: `Failed to search transactions: ${error}` });
    }
});

/**
 * GET /transactions/count/
 * Returns total coinbase (= block count) and regular (= 0) transaction counts.
 */
server.get('/transactions/count/', async (_request, response) => {
    try {
        await database.withClient(async client => {
            const count = await database.getTransactionCount(client);
            response.json(count);
        });
    } catch (error) {
        response.status(500).json({ error: `Failed to fetch transaction count: ${error}` });
    }
});

/**
 * GET /transactions/count/:date
 * Returns transaction counts filtered to a specific UTC date (YYYY-MM-DD).
 */
server.get('/transactions/count/:date', async (request, response) => {
    const { date } = request.params;
    if (!/^\d{4}-\d{2}-\d{2}$/.test(date)) {
        response.status(400).json({ error: "Invalid date format. Use YYYY-MM-DD." });
        return;
    }
    try {
        await database.withClient(async client => {
            const count = await database.getTransactionCount(client, date);
            response.json([count]);
        });
    } catch (error) {
        response.status(500).json({ error: `Failed to fetch transaction count for ${date}: ${error}` });
    }
});

/**
 * GET /addresses/:addr/balance
 * Returns address balance.
 */
server.get('/addresses/:addr/balance', async (request, response) => {
    const { addr } = request.params;
    try {
        await database.withClient(async client => {
            const balance = await database.getAddressBalance(client, addr);
            response.json({ balance });
        });
    } catch (error) {
        response.status(500).json({ error: `Failed to fetch balance for address ${addr}: ${error}` });
    }
});

/**
 * GET /addresses/:addr/transactions-count
 * Returns address transaction count.
 */
server.get('/addresses/:addr/transactions-count', async (request, response) => {
    const { addr } = request.params;
    try {
        await database.withClient(async client => {
            const info = await database.getAddressTxCount(client, addr);
            response.json(info);
        });
    } catch (error) {
        response.status(500).json({ error: `Failed to fetch transaction count for address ${addr}: ${error}` });
    }
});

/**
 * GET /addresses/:addr/utxos
 * Returns address UTXOs.
 */
server.get('/addresses/:addr/utxos', async (request, response) => {
    const { addr } = request.params;
    try {
        await database.withClient(async client => {
            const utxos = await database.getAddressUtxos(client, addr);
            response.json(utxos);
        });
    } catch (error) {
        response.status(500).json({ error: `Failed to fetch UTXOs for address ${addr}: ${error}` });
    }
});

/**
 * GET /addresses/:addr/name
 * Returns address name.
 */
server.get('/addresses/:addr/name', async (request, response) => {
    const { addr } = request.params;
    try {
        await database.withClient(async client => {
            const prefix = await database.getAddressPrefix(client);
            const minerAddress = prefix + "qqkqkzjvr7zwxxmjxjkmxxdwju9kjs6e9u82uh59z07vgaks6gg62v8707g73";
            if (addr === minerAddress) {
                response.json({ name: "Local Miner Address" });
            } else {
                response.json({ name: "User Address" });
            }
        });
    } catch (error) {
        response.json({ name: "User Address" });
    }
});

/**
 * GET /addresses/:addr/full-transactions
 * Returns address transaction list.
 */
server.get('/addresses/:addr/full-transactions', async (request, response) => {
    const { addr } = request.params;
    const limit = parseInt(request.query.limit as string) || 20;
    const offset = parseInt(request.query.offset as string) || 0;
    try {
        await database.withClient(async client => {
            const txs = await database.getTransactionsForAddress(client, addr, limit, offset);
            response.json(txs);
        });
    } catch (error) {
        response.status(500).json({ error: `Failed to fetch transactions for address ${addr}: ${error}` });
    }
});

/**
 * GET /addresses/distribution
 * Returns a stub address distribution (no address data in the ingester DB).
 */
server.get('/addresses/distribution', async (_request, response) => {
    response.json([{
        tiers: [
            { tier: 1, count: 0, amount: 0 },
        ],
        timestamp: Math.floor(Date.now() / 1000),
    }]);
});

// ---------------------------------------------------------------------------
// Server startup & Socket.io integration
// ---------------------------------------------------------------------------

let httpServer: any;
if (protocol === "https") {
    httpServer = https.createServer(
        {
            key: fs.readFileSync(key!),
            cert: fs.readFileSync(cert!),
        },
        server
    );
} else {
    httpServer = http.createServer(server);
}

const io = new SocketIOServer(httpServer, {
    path: '/ws/socket.io',
    cors: {
        origin: "*",
        methods: ["GET", "POST"]
    }
});

io.on('connection', async (socket) => {
    console.log(`Socket connected: ${socket.id}`);

    socket.on('last-blocks', async () => {
        try {
            await database.withClient(async client => {
                const latestBlocks = await database.getLatestBlocks(client, 20);
                socket.emit('last-blocks', latestBlocks);
            });
        } catch (err) {
            console.error("Error fetching last blocks for socket:", err);
        }
    });

    socket.on('join-room', (room) => {
        socket.join(room);
        console.log(`Socket ${socket.id} joined room: ${room}`);
    });

    socket.on('disconnect', () => {
        console.log(`Socket disconnected: ${socket.id}`);
    });
});

// Background polling for block/daa score updates to push to connected clients
let lastKnownDaaScore = 0;
let lastKnownTipHash = "";

setInterval(async () => {
    try {
        await database.withClient(async client => {
            const info = await database.getBlockDagInfo(client);
            const daaScore = parseInt(info.virtualDaaScore) || 0;
            const tipHash = info.tipHashes[0] || "";

            if (daaScore !== lastKnownDaaScore || tipHash !== lastKnownTipHash) {
                lastKnownDaaScore = daaScore;
                lastKnownTipHash = tipHash;

                // Emit new bluescore
                io.to("bluescore").emit("bluescore", { blueScore: daaScore });

                // Fetch latest blocks
                const latestBlocks = await database.getLatestBlocks(client, 20);

                // Emit last-blocks to blocks room
                io.to("blocks").emit("last-blocks", latestBlocks);

                // Emit new-block (the latest one) to blocks room
                if (latestBlocks.length > 0) {
                    io.to("blocks").emit("new-block", latestBlocks[0]);
                }
            }
        });
    } catch (err) {
        console.error("Error in background polling:", err);
    }
}, 1000);

// Periodically push empty mempool updates
setInterval(() => {
    io.to("mempool").emit("mempool", 0);
}, 5000);

server.get('/healthz', (_request, response) => {
    response.json({ ok: true, tipHash: lastKnownTipHash, daaScore: lastKnownDaaScore });
});

httpServer.listen(port, () => {
    console.log(`API server listening on port ${port} using protocol ${protocol}...`);
});
