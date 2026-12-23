import moment from "moment";
import { useContext, useEffect, useRef, useState } from "react";
import { FaDiceD20, FaPause, FaPlay } from 'react-icons/fa';
import { useNavigate } from "react-router";
import { Link } from "react-router-dom";
import LastBlocksContext from "./LastBlocksContext";

const BlockOverview = (props) => {
    const { blocks, isConnected } = useContext(LastBlocksContext);
    const [tempBlocks, setTempBlocks] = useState([]);
    const [keepUpdating, setKeepUpdating] = useState(true);
    const navigate = useNavigate();

    const keepUpdatingRef = useRef();
    keepUpdatingRef.current = keepUpdating;

    useEffect(() => {
        if (keepUpdatingRef.current) {
            setTempBlocks(blocks);
        }
    }, [blocks]);

    const sortedBlocks = [...tempBlocks]
        .sort((a, b) => b.blueScore - a.blueScore)
        .slice(0, props.lines);

    return (
        <div className="block-overview">
            <div className="d-flex flex-row align-items-center justify-content-between w-100 px-2">
                <div className="d-flex flex-row align-items-center">
                    {!keepUpdating ? (
                        <FaPlay id="play-button" className="play-button" onClick={() => setKeepUpdating(true)} />
                    ) : (
                        <FaPause id="pause-button" className="play-button" onClick={() => setKeepUpdating(false)} />
                    )}
                    <h4 className="block-overview-header mb-0 ms-2">
                        <FaDiceD20 className={isConnected && keepUpdating ? "rotate me-2" : "me-2"} size="1.4rem" />
                        LATEST BLOCKS
                    </h4>
                </div>
                {props.lines <= 15 && (
                    <Link to="/blocks" className="btn btn-sm btn-outline-info">
                        View all →
                    </Link>
                )}
            </div>

            <div className="block-overview-content mt-2">
                <table className="styled-table w-100">
                    <thead>
                        <tr>
                            <th>Block</th>
                            {props.small ? null : <th>BlueScore</th>}
                            <th>TXs</th>
                            <th width="100%">Hash</th>
                        </tr>
                    </thead>
                    <tbody>
                        {sortedBlocks.map((x) => (
                            <tr
                                key={x.block_hash}
                                onClick={() => navigate(`/blocks/${x.block_hash}`)}
                                style={{ cursor: 'pointer' }}
                            >
                                <td className="table-timestamp table-cell">
                                    <span className="eth-feed-pill me-2">Bk</span>
                                    {moment(parseInt(x.timestamp, 10)).format("HH:mm:ss")}
                                </td>
                                {props.small ? null : <td className="table-cell">{x.blueScore}</td>}
                                <td className="table-cell">
                                    <span className="eth-feed-pill">{x.txCount}</span>
                                </td>
                                <td className="hashh table-cell">
                                    <Link to={`/blocks/${x.block_hash}`} className="eth-inline-link">
                                        {x.block_hash}
                                    </Link>
                                </td>
                            </tr>
                        ))}
                    </tbody>
                </table>
            </div>
        </div>
    );
};

export default BlockOverview;
