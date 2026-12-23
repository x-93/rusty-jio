import 'bootstrap/dist/css/bootstrap.min.css';
import 'font-awesome/css/font-awesome.min.css';
import { useContext, useEffect, useState } from 'react';
import { Badge, Button, Col, Container, Form, InputGroup, Modal, Row, Spinner } from 'react-bootstrap';
import { useNavigate } from 'react-router';
import { Link } from 'react-router-dom';
import './App.scss';
import BalanceModal from './components/BalanceModal';
import BlockOverview from './components/BlockOverview';
import BlueScoreContext from './components/BlueScoreContext';
import LastBlocksContext from './components/LastBlocksContext';
import MempoolContext from './components/MempoolContext';
import PriceContext from './components/PriceContext';
import TxOverview from './components/TxOverview';
import { numberWithCommas } from './helper';
import {
    getBlock,
    getBlockReward,
    getBlockdagInfo,
    getCoinSupply,
    getFeeEstimate,
    getHashrate,
    getJiopadInfo,
} from './jio-api-client';
import { ADDRESS_PREFIX, API_SERVER, JIO_UNIT, SUFFIX } from './explorer_constants';

function formatHashrate(hps) {
    const v = Number(hps || 0);
    if (v <= 0) return '0 H/s';
    const units = ['H/s', 'KH/s', 'MH/s', 'GH/s', 'TH/s', 'PH/s'];
    let idx = 0;
    let val = v;
    while (val >= 1000 && idx < units.length - 1) {
        val /= 1000;
        idx++;
    }
    return `${val.toFixed(2)} ${units[idx]}`;
}

function shortHash(h) {
    if (!h || h.length < 18) return h || '--';
    return `${h.slice(0, 10)}...${h.slice(-8)}`;
}

function Dashboard() {
    const [show, setShow] = useState(false);
    const navigate = useNavigate();
    const handleClose = () => setShow(false);
    const [showLoadingModal, setShowLoadingModal] = useState(false);
    const [balance] = useState(0);
    const [address] = useState(ADDRESS_PREFIX);

    const { blueScore } = useContext(BlueScoreContext);
    const { isConnected } = useContext(LastBlocksContext);
    const { mempool } = useContext(MempoolContext);
    const { price } = useContext(PriceContext);

    const [dagInfo, setDagInfo] = useState(null);
    const [nodeInfo, setNodeInfo] = useState(null);
    const [supply, setSupply] = useState(null);
    const [blockReward, setBlockReward] = useState(null);
    const [hashrateHps, setHashrateHps] = useState(0);
    const [feeRate, setFeeRate] = useState(null);
    const [health, setHealth] = useState(null);

    const refreshMetrics = async () => {
        const [dagRes, nodeRes, supRes, rewardRes, hrRes, feeRes, healthRes] = await Promise.allSettled([
            getBlockdagInfo(),
            getJiopadInfo(),
            getCoinSupply(),
            getBlockReward(),
            getHashrate(),
            getFeeEstimate(),
            fetch(`${API_SERVER}/healthz`).then((r) => r.json()),
        ]);

        if (dagRes.status === 'fulfilled' && dagRes.value) setDagInfo(dagRes.value);
        if (nodeRes.status === 'fulfilled' && nodeRes.value) setNodeInfo(nodeRes.value);
        if (supRes.status === 'fulfilled' && supRes.value && !supRes.value.error) setSupply(supRes.value);
        if (rewardRes.status === 'fulfilled' && rewardRes.value?.blockreward != null) {
            setBlockReward(Number(rewardRes.value.blockreward));
        }
        if (hrRes.status === 'fulfilled' && hrRes.value?.hashrate != null) {
            setHashrateHps(Number(hrRes.value.hashrate) * 1e12);
        }
        if (feeRes.status === 'fulfilled' && feeRes.value?.normalBuckets?.[0]?.feerate != null) {
            setFeeRate(feeRes.value.normalBuckets[0].feerate);
        }
        if (healthRes.status === 'fulfilled' && healthRes.value) setHealth(healthRes.value);
    };

    useEffect(() => {
        refreshMetrics();
        const timer = setInterval(refreshMetrics, 2000);
        return () => clearInterval(timer);
    }, []);

    const search = (e) => {
        e.preventDefault();
        const v = (e.target.searchInput.value || '').trim();
        if (!v) return;

        if (v.length === 64) {
            setShowLoadingModal(true);
            getBlock(v)
                .then((data) => {
                    if (data.detail === 'Block not found') {
                        navigate(`/txs/${v}`);
                    } else {
                        navigate(`/blocks/${v}`);
                    }
                })
                .catch(() => navigate(`/txs/${v}`))
                .finally(() => setShowLoadingModal(false));
        } else if (v.startsWith(ADDRESS_PREFIX) || v.startsWith('jio:') || v.startsWith('jiotest:')) {
            navigate(`/addresses/${v}`);
        }
    };

    const daaDisplay = blueScore || dagInfo?.virtualDaaScore || 0;
    const circJio = supply?.circulatingSupply
        ? Math.round(Number(supply.circulatingSupply) / 100_000_000)
        : 0;
    const maxJio = supply?.maxSupply
        ? Math.round(Number(supply.maxSupply) / 100_000_000)
        : null;
    const supplyPct = maxJio && maxJio > 0 ? ((circJio / maxJio) * 100).toFixed(4) : '0';
    const maxSupplyLabel = maxJio
        ? (maxJio >= 1e9 && maxJio % 1e9 === 0 ? `${maxJio / 1e9}B` : numberWithCommas(maxJio))
        : '--';
    const bpsDisplay = health?.bps != null ? `${Number(health.bps).toFixed(2)} BPS` : '--';

    return (
        <div>
            <Modal show={showLoadingModal} animation={false} centered>
                <Modal.Body className="d-flex flex-row justify-content-center" style={{ backgroundColor: '#181D30' }}>
                    <Spinner animation="border" variant="primary" size="xl" />
                </Modal.Body>
            </Modal>

            <div className="row1">
                <Container className="firstRow webpage" fluid>
                    <div className="eth-hero-top">
                        <div className="eth-hero-title-wrap">
                            <img className="big-jio-icon" src="/k-icon-glow.png" alt="Jio" />
                            <div>
                                <div className="eth-hero-title">
                                    The Jio BlockDAG Explorer{SUFFIX}
                                </div>
                                <div className="eth-hero-sub">
                                    <Badge bg={isConnected ? 'success' : 'danger'} className="me-2">
                                        {isConnected ? 'LIVE STREAM' : 'CONNECTING'}
                                    </Badge>
                                    <span className="me-3">Network: <strong>{dagInfo?.networkName || '--'}</strong></span>
                                    <span>Throughput: <strong>{bpsDisplay}</strong></span>
                                </div>
                            </div>
                        </div>
                        <div className="eth-hero-actions">
                            <Link to="/dag" className="btn btn-sm btn-outline-info">
                                <i className="fa fa-project-diagram me-1" /> Live JGI Graph
                            </Link>
                            <Link to="/blocks" className="btn btn-sm btn-outline-light">
                                Blocks
                            </Link>
                            <Link to="/txs" className="btn btn-sm btn-outline-light">
                                Transactions
                            </Link>
                        </div>
                    </div>

                    <Form onSubmit={search} className="mt-3">
                        <InputGroup className="dashboard-search-box eth-search-wide">
                            <Form.Control
                                className="bg-light text-dark shadow-none"
                                name="searchInput"
                                type="text"
                                placeholder={`Search by Block Hash (64 hex), Txn Hash, or Address (${ADDRESS_PREFIX}...)`}
                            />
                            <Button type="submit" className="shadow-none searchButton" variant="dark">
                                <i className="fa fa-search me-1" /> Search
                            </Button>
                        </InputGroup>
                    </Form>
                </Container>
            </div>

            <div className="row2">
                <Container className="secondRow webpage" fluid>
                    <div className="eth-kpi-panel">
                        <Row className="g-3">
                            <Col xs={12} md={6} lg={4}>
                                <div className="eth-kpi-card">
                                    <div className="eth-kpi-label">
                                        <i className="fa fa-cubes me-2 text-info" />VIRTUAL DAA / BLUE SCORE
                                    </div>
                                    <div className="eth-kpi-value">{numberWithCommas(daaDisplay)}</div>
                                    <div className="eth-kpi-meta">
                                        <span>Rate: <strong>{bpsDisplay}</strong></span>
                                        <span>Synced: <strong>{nodeInfo?.isSynced ? 'Yes' : 'No'}</strong></span>
                                    </div>
                                </div>
                            </Col>

                            <Col xs={12} md={6} lg={4}>
                                <div className="eth-kpi-card">
                                    <div className="eth-kpi-label">
                                        <i className="fa fa-coins me-2 text-warning" />CIRCULATING SUPPLY ({JIO_UNIT})
                                    </div>
                                    <div className="eth-kpi-value">{numberWithCommas(circJio)} {JIO_UNIT}</div>
                                    <div className="eth-kpi-meta">
                                        <span>{supplyPct}% of {maxSupplyLabel} max</span>
                                        <span>Price: <strong>${price || '0.0000'}</strong></span>
                                    </div>
                                </div>
                            </Col>

                            <Col xs={12} md={6} lg={4}>
                                <div className="eth-kpi-card">
                                    <div className="eth-kpi-label">
                                        <i className="fa fa-tachometer-alt me-2 text-success" />NETWORK HASHRATE &amp; DIFFICULTY
                                    </div>
                                    <div className="eth-kpi-value">{formatHashrate(hashrateHps)}</div>
                                    <div className="eth-kpi-meta">
                                        <span>Difficulty: <strong>{dagInfo?.difficulty ? Number(dagInfo.difficulty).toFixed(2) : '--'}</strong></span>
                                        <span>Reward: <strong>{blockReward != null ? `${blockReward} ${JIO_UNIT}` : '--'}</strong></span>
                                    </div>
                                </div>
                            </Col>

                            <Col xs={12} md={6} lg={4}>
                                <div className="eth-kpi-card">
                                    <div className="eth-kpi-label">
                                        <i className="fa fa-code-branch me-2 text-info" />DAG TIPS &amp; VIRTUAL SINK
                                    </div>
                                    <div className="eth-kpi-value">
                                        {(dagInfo?.tipHashes || []).length} Active Tip{(dagInfo?.tipHashes || []).length === 1 ? '' : 's'}
                                    </div>
                                    <div className="eth-kpi-meta">
                                        <span>
                                            Sink:{' '}
                                            {dagInfo?.sink ? (
                                                <Link to={`/blocks/${dagInfo.sink}`} className="eth-inline-link">
                                                    {shortHash(dagInfo.sink)}
                                                </Link>
                                            ) : '--'}
                                        </span>
                                    </div>
                                </div>
                            </Col>

                            <Col xs={12} md={6} lg={4}>
                                <div className="eth-kpi-card">
                                    <div className="eth-kpi-label">
                                        <i className="fa fa-bolt me-2 text-warning" />MEMPOOL &amp; FEE RATE
                                    </div>
                                    <div className="eth-kpi-value">{nodeInfo?.mempoolSize != null ? Number(nodeInfo.mempoolSize) : (mempool ?? 0)} Pending Txs</div>
                                    <div className="eth-kpi-meta">
                                        <span>Normal Fee: <strong>{feeRate != null ? `${feeRate} sompi/g` : '--'}</strong></span>
                                        <span>UTXO Index: <strong>{nodeInfo?.isUtxoIndexed ? 'Active' : 'Off'}</strong></span>
                                    </div>
                                </div>
                            </Col>

                            <Col xs={12} md={6} lg={4}>
                                <div className="eth-kpi-card">
                                    <div className="eth-kpi-label">
                                        <i className="fa fa-server me-2 text-success" />JIOPAD NODE &amp; PRUNING
                                    </div>
                                    <div className="eth-kpi-value">
                                        {nodeInfo?.serverVersion ? `v${nodeInfo.serverVersion}` : '--'} <span className="eth-kpi-sub">({health?.cachedBlocks || 0} cached)</span>
                                    </div>
                                    <div className="eth-kpi-meta">
                                        <span>
                                            Prune:{' '}
                                            {dagInfo?.pruningPointHash ? (
                                                <Link to={`/blocks/${dagInfo.pruningPointHash}`} className="eth-inline-link">
                                                    {shortHash(dagInfo.pruningPointHash)}
                                                </Link>
                                            ) : '--'}
                                        </span>
                                    </div>
                                </div>
                            </Col>
                        </Row>
                    </div>
                </Container>
            </div>

            <div className="row4">
                <Container className="fourthRow webpage" fluid>
                    <Row className="g-4">
                        <Col xs={12} lg={6}>
                            <BlockOverview lines={10} />
                        </Col>
                        <Col xs={12} lg={6}>
                            <TxOverview lines={10} />
                        </Col>
                    </Row>
                </Container>
            </div>

            <BalanceModal handleClose={handleClose} show={show} address={address} balance={balance} />
        </div>
    );
}

export default Dashboard;
