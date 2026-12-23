import { useContext, useEffect, useRef, useState } from "react";
import { OverlayTrigger, Tooltip } from "react-bootstrap";
import { BiHide } from "react-icons/bi";
import { FaPause, FaPlay } from "react-icons/fa";
import { RiMoneyDollarCircleFill } from 'react-icons/ri';
import { Link } from "react-router-dom";
import { JIO_UNIT } from "../explorer_constants";
import { numberWithCommas } from "../helper";
import LastBlocksContext from "./LastBlocksContext";

const TxOverview = (props) => {
    const [tempBlocks, setTempBlocks] = useState([]);
    const [keepUpdating, setKeepUpdating] = useState(true);
    const [ignoreCoinbaseTx, setIgnoreCoinbaseTx] = useState(false);

    const keepUpdatingRef = useRef();
    keepUpdatingRef.current = keepUpdating;

    const { blocks, isConnected } = useContext(LastBlocksContext);

    useEffect(() => {
        if (keepUpdatingRef.current) {
            setTempBlocks(blocks);
        }
    }, [blocks]);

    const toggleCoinbaseTransactions = () => {
        setIgnoreCoinbaseTx(!ignoreCoinbaseTx);
    };

    const txRows = [...tempBlocks]
        .sort((a, b) => b.blueScore - a.blueScore)
        .flatMap((block) =>
            (block.txs || [])
                .slice(ignoreCoinbaseTx ? 1 : 0)
                .flatMap((tx) =>
                    (tx.outputs || []).map((output, outputIndex) => ({
                        amount: output[1],
                        address: output[0],
                        txId: tx.txId,
                        blockHash: block.block_hash,
                        outputIndex,
                    }))
                )
        )
        .filter((v, i, a) =>
            a.findIndex((v2) => {
                const { blockHash: _, ...vWithout } = v;
                const { blockHash: __, ...v2Without } = v2;
                return JSON.stringify(vWithout) === JSON.stringify(v2Without);
            }) === i
        )
        .slice(0, props.lines);

    return (
        <div className="block-overview mb-4">
            <div className="d-flex flex-row align-items-center justify-content-between w-100 px-2">
                <div className="d-flex flex-row align-items-center">
                    {!keepUpdating ? (
                        <FaPlay id="play-button" className="play-button" onClick={() => setKeepUpdating(true)} />
                    ) : (
                        <FaPause id="pause-button" className="play-button" onClick={() => setKeepUpdating(false)} />
                    )}
                    <OverlayTrigger overlay={<Tooltip id="tooltip-kgi">{ignoreCoinbaseTx ? "Show" : "Hide"} coinbase transactions</Tooltip>}>
                        <span>
                            <BiHide
                                className={`mx-2 hide-button ${ignoreCoinbaseTx && "hide-button-active"}`}
                                onClick={toggleCoinbaseTransactions}
                            />
                        </span>
                    </OverlayTrigger>
                    <h4 className="block-overview-header mb-0">
                        <RiMoneyDollarCircleFill className={isConnected && keepUpdating ? "rotate me-2" : "me-2"} size="1.4rem" />
                        LATEST TRANSACTIONS
                    </h4>
                </div>
                {props.lines <= 15 && (
                    <Link to="/txs" className="btn btn-sm btn-outline-info">
                        View all →
                    </Link>
                )}
            </div>

            <div className="block-overview-content mt-2">
                <table className="styled-table w-100">
                    <thead>
                        <tr>
                            <th>Tx Id</th>
                            <th>Amount</th>
                            <th width="100%">Recipient</th>
                        </tr>
                    </thead>
                    <tbody>
                        {txRows.map((x) => (
                            <tr
                                id={x.address}
                                txid={x.txId}
                                key={`${x.address}_${x.txId}_${x.outputIndex}`}
                                blockHash={x.blockHash}
                            >
                                <Link to={`/txs/${x.txId}?blockHash=${x.blockHash}`} className="table-cell-link-styled">
                                    <span className="eth-feed-pill me-2">Tx</span>
                                    {x.txId.slice(0, 10)}
                                </Link>
                                <Link to={`/txs/${x.txId}?blockHash=${x.blockHash}`} className="table-cell-link-styled">
                                    <span className="eth-feed-pill">{numberWithCommas(x.amount / 100000000)}&nbsp;{JIO_UNIT}</span>
                                </Link>
                                <Link to={`/addresses/${x.address}`} className="table-cell-link-styled">
                                    {x.address}
                                </Link>
                            </tr>
                        ))}
                    </tbody>
                </table>
            </div>
        </div>
    );
};

export default TxOverview;
