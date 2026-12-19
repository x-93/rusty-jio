//! Store prefix registry isolating consensus, component, and index tables.

/// Unique byte prefix identifier for a logical database store.
pub type DbStorePrefix = u8;

/// We use `u8::MAX` which is never a valid block level. Also note that through
/// the [`DatabaseStorePrefixes`] enum we make sure it is not used as a prefix as well.
pub const SEPARATOR: u8 = u8::MAX;

/// Canonical store prefixes isolating consensus, component, and index tables
/// inside a single key-value database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum DatabaseStorePrefixes {
    // ---- Consensus ----
    /// Accepted transaction IDs per mergeset block.
    AcceptanceData = 1,
    /// Full block transaction bodies.
    BlockTransactions = 2,
    /// Non-DAA mergeset blocks.
    NonDaaMergeset = 3,
    /// Block depth cache.
    BlockDepth = 4,
    /// GHOSTDAG block data.
    Ghostdag = 5,
    /// Compact GHOSTDAG block data.
    GhostdagCompact = 6,
    /// Current headers-selected tip.
    HeadersSelectedTip = 7,
    /// Full block headers.
    Headers = 8,
    /// Compact headers.
    HeadersCompact = 9,
    /// Historical pruning points.
    PastPruningPoints = 10,
    /// Pruning point UTXO set.
    PruningUtxoset = 11,
    /// Pruning point UTXO sync position.
    PruningUtxosetPosition = 12,
    /// Current pruning point.
    PruningPoint = 13,
    /// History root commitment.
    HistoryRoot = 14,
    /// Reachability interval data.
    Reachability = 15,
    /// Reachability reindex root.
    ReachabilityReindexRoot = 16,
    /// Reachability parent/child relations.
    ReachabilityRelations = 17,
    /// Direct DAG parent relations.
    RelationsParents = 18,
    /// Direct DAG child relations.
    RelationsChildren = 19,
    /// Selected chain hash indexed by blue score/index.
    ChainHashByIndex = 20,
    /// Selected chain index keyed by block hash.
    ChainIndexByHash = 21,
    /// Highest selected chain index.
    ChainHighestIndex = 22,
    /// Block validation statuses.
    Statuses = 23,
    /// Active DAG tips.
    Tips = 24,
    /// Per-block UTXO diffs.
    UtxoDiffs = 25,
    /// Per-block QuHash UTXO commitments/multisets.
    UtxoMultisets = 26,
    /// Virtual UTXO set.
    VirtualUtxoset = 27,
    /// Virtual processor state.
    VirtualState = 28,
    /// DAGKNIGHT adaptive k-cluster ordering metadata.
    DagKnight = 29,

    // ---- Decomposed reachability stores ----
    /// Reachability tree children.
    ReachabilityTreeChildren = 30,
    /// Reachability future covering set.
    ReachabilityFutureCoveringSet = 31,

    // ---- Metadata ----
    /// Multi-consensus metadata.
    MultiConsensusMetadata = 124,
    /// Consensus entries metadata.
    ConsensusEntries = 125,

    // ---- Components ----
    /// Known peer addresses.
    Addresses = 128,
    /// Banned peer addresses.
    BannedAddresses = 129,

    // ---- Indexes ----
    /// Address UTXO index.
    UtxoIndex = 192,
    /// UTXO index tips.
    UtxoIndexTips = 193,
    /// Circulating supply counter.
    CirculatingSupply = 194,

    // ---- Separator ----
    /// Reserved as a key separator.
    Separator = SEPARATOR,
}

impl DatabaseStorePrefixes {
    /// Returns the single-byte array representation of this prefix.
    pub const fn as_bytes(self) -> [u8; 1] {
        [self as u8]
    }

    /// Converts a raw `u8` into a [`DatabaseStorePrefixes`] variant, if valid.
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::AcceptanceData),
            2 => Some(Self::BlockTransactions),
            3 => Some(Self::NonDaaMergeset),
            4 => Some(Self::BlockDepth),
            5 => Some(Self::Ghostdag),
            6 => Some(Self::GhostdagCompact),
            7 => Some(Self::HeadersSelectedTip),
            8 => Some(Self::Headers),
            9 => Some(Self::HeadersCompact),
            10 => Some(Self::PastPruningPoints),
            11 => Some(Self::PruningUtxoset),
            12 => Some(Self::PruningUtxosetPosition),
            13 => Some(Self::PruningPoint),
            14 => Some(Self::HistoryRoot),
            15 => Some(Self::Reachability),
            16 => Some(Self::ReachabilityReindexRoot),
            17 => Some(Self::ReachabilityRelations),
            18 => Some(Self::RelationsParents),
            19 => Some(Self::RelationsChildren),
            20 => Some(Self::ChainHashByIndex),
            21 => Some(Self::ChainIndexByHash),
            22 => Some(Self::ChainHighestIndex),
            23 => Some(Self::Statuses),
            24 => Some(Self::Tips),
            25 => Some(Self::UtxoDiffs),
            26 => Some(Self::UtxoMultisets),
            27 => Some(Self::VirtualUtxoset),
            28 => Some(Self::VirtualState),
            29 => Some(Self::DagKnight),
            30 => Some(Self::ReachabilityTreeChildren),
            31 => Some(Self::ReachabilityFutureCoveringSet),
            124 => Some(Self::MultiConsensusMetadata),
            125 => Some(Self::ConsensusEntries),
            128 => Some(Self::Addresses),
            129 => Some(Self::BannedAddresses),
            192 => Some(Self::UtxoIndex),
            193 => Some(Self::UtxoIndexTips),
            194 => Some(Self::CirculatingSupply),
            SEPARATOR => Some(Self::Separator),
            _ => None,
        }
    }
}

impl TryFrom<u8> for DatabaseStorePrefixes {
    type Error = u8;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        Self::from_u8(value).ok_or(value)
    }
}

impl From<DatabaseStorePrefixes> for Vec<u8> {
    fn from(value: DatabaseStorePrefixes) -> Self {
        [value as u8].to_vec()
    }
}

impl From<DatabaseStorePrefixes> for u8 {
    fn from(value: DatabaseStorePrefixes) -> Self {
        value as u8
    }
}

impl AsRef<[u8]> for DatabaseStorePrefixes {
    fn as_ref(&self) -> &[u8] {
        match self {
            Self::AcceptanceData => &[Self::AcceptanceData as u8],
            Self::BlockTransactions => &[Self::BlockTransactions as u8],
            Self::NonDaaMergeset => &[Self::NonDaaMergeset as u8],
            Self::BlockDepth => &[Self::BlockDepth as u8],
            Self::Ghostdag => &[Self::Ghostdag as u8],
            Self::GhostdagCompact => &[Self::GhostdagCompact as u8],
            Self::HeadersSelectedTip => &[Self::HeadersSelectedTip as u8],
            Self::Headers => &[Self::Headers as u8],
            Self::HeadersCompact => &[Self::HeadersCompact as u8],
            Self::PastPruningPoints => &[Self::PastPruningPoints as u8],
            Self::PruningUtxoset => &[Self::PruningUtxoset as u8],
            Self::PruningUtxosetPosition => &[Self::PruningUtxosetPosition as u8],
            Self::PruningPoint => &[Self::PruningPoint as u8],
            Self::HistoryRoot => &[Self::HistoryRoot as u8],
            Self::Reachability => &[Self::Reachability as u8],
            Self::ReachabilityReindexRoot => &[Self::ReachabilityReindexRoot as u8],
            Self::ReachabilityRelations => &[Self::ReachabilityRelations as u8],
            Self::RelationsParents => &[Self::RelationsParents as u8],
            Self::RelationsChildren => &[Self::RelationsChildren as u8],
            Self::ChainHashByIndex => &[Self::ChainHashByIndex as u8],
            Self::ChainIndexByHash => &[Self::ChainIndexByHash as u8],
            Self::ChainHighestIndex => &[Self::ChainHighestIndex as u8],
            Self::Statuses => &[Self::Statuses as u8],
            Self::Tips => &[Self::Tips as u8],
            Self::UtxoDiffs => &[Self::UtxoDiffs as u8],
            Self::UtxoMultisets => &[Self::UtxoMultisets as u8],
            Self::VirtualUtxoset => &[Self::VirtualUtxoset as u8],
            Self::VirtualState => &[Self::VirtualState as u8],
            Self::DagKnight => &[Self::DagKnight as u8],
            Self::ReachabilityTreeChildren => &[Self::ReachabilityTreeChildren as u8],
            Self::ReachabilityFutureCoveringSet => &[Self::ReachabilityFutureCoveringSet as u8],
            Self::MultiConsensusMetadata => &[Self::MultiConsensusMetadata as u8],
            Self::ConsensusEntries => &[Self::ConsensusEntries as u8],
            Self::Addresses => &[Self::Addresses as u8],
            Self::BannedAddresses => &[Self::BannedAddresses as u8],
            Self::UtxoIndex => &[Self::UtxoIndex as u8],
            Self::UtxoIndexTips => &[Self::UtxoIndexTips as u8],
            Self::CirculatingSupply => &[Self::CirculatingSupply as u8],
            Self::Separator => &[Self::Separator as u8],
        }
    }
}

impl IntoIterator for DatabaseStorePrefixes {
    type Item = u8;
    type IntoIter = <[u8; 1] as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        [self as u8].into_iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_as_ref() {
        let prefix = DatabaseStorePrefixes::AcceptanceData;
        assert_eq!(&[prefix as u8], prefix.as_ref());
        assert_eq!(
            size_of::<u8>(),
            size_of::<DatabaseStorePrefixes>(),
            "DatabaseStorePrefixes is expected to have the same memory layout of u8"
        );
        assert_eq!(
            DatabaseStorePrefixes::try_from(u8::from(DatabaseStorePrefixes::DagKnight)),
            Ok(DatabaseStorePrefixes::DagKnight)
        );
        assert_eq!(DatabaseStorePrefixes::try_from(200), Err(200));
    }
}
