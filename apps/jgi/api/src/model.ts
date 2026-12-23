export type BlocksAndEdgesAndHeightGroups = {
    blocks: Block[],
    edges: Edge[],
    heightGroups: HeightGroup[],
};

export type Block = {
    id: number,
    blockHash: string,
    timestamp: number,
    parentIds: number[],
    height: number,
    daaScore: number,
    heightGroupIndex: number,
    selectedParentId: number | null,
    color: string,
    isInVirtualSelectedParentChain: boolean,
    mergeSetRedIds: number[],
    mergeSetBlueIds: number[],
};

export type Edge = {
    fromBlockId: number,
    toBlockId: number,
    fromHeight: number,
    toHeight: number,
    fromHeightGroupIndex: number,
    toHeightGroupIndex: number,
};

export type HeightGroup = {
    height: number,
    size: number,
};

export type BlockHashById = {
    id: number,
    hash: string,
};

export type AppConfig = {
    jiopadVersion: string,
    processingVersion: string,
    network: string,
    apiVersion: string,
};

// --- Jioscan endpoint types ---

export type BlockDagInfo = {
    networkName: string,
    blockCount: string,
    headerCount: string,
    tipHashes: string[],
    difficulty: number,
    pastMedianTime: string,
    virtualParentHashes: string[],
    pruningPointHash: string[],
    virtualDaaScore: string,
};

export type CoinSupply = {
    circulatingSupply: number,
    maxSupply: number,
};

export type BlockReward = {
    blockreward: number,
};

export type HalvingInfo = {
    nextHalvingTimestamp: number,
    nextHalvingDate: string,
    nextHalvingAmount: number,
};

export type JiodInfo = {
    mempoolSize: string,
    serverVersion: string,
    isUtxoIndexed: boolean,
    isSynced: boolean,
    p2pIdHashed: string,
};

export type FeeEstimate = {
    priorityBucket: { feerate: number, estimateSeconds: number },
    normalBuckets: { feerate: number, estimateSeconds: number }[],
    lowBuckets: { feerate: number, estimateSeconds: number }[],
};

export type TransactionCount = {
    timestamp: number,
    dateTime: string,
    coinbase: number,
    regular: number,
};

export type AddressDistribution = {
    tiers: { tier: number, count: number, amount: number }[],
    timestamp: number,
};