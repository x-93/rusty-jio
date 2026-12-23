import { faDiagramProject } from '@fortawesome/free-solid-svg-icons';
import { FontAwesomeIcon } from '@fortawesome/react-fontawesome';
import moment from "moment";
import { useContext, useEffect, useState } from "react";
import { getBlockdagInfo, getFeeEstimate, getHashrate, getHashrateMax, getJiopadInfo } from '../jio-api-client';
import { numberWithCommas } from "../helper";
import { BPS, JIO_UNIT } from "../explorer_constants";
import MempoolContext from "./MempoolContext";


const BlockDAGBox = () => {

    const [virtualDaaScore, setVirtualDaaScore] = useState(localStorage.getItem("cacheVirtualDaaScore") || "");
    const [hashrate, setHashrate] = useState(localStorage.getItem("cacheHashrate"));
    const [mempoolView, setMempoolView] = useState(0);
    const [maxHashrate, setMaxHashrate] = useState(localStorage.getItem("cacheHashrateMax"));
    const [maxHashrateTimestamp, setMaxHashrateTimestamp] = useState(localStorage.getItem("cacheMaxHashrateTimestamp"));
    const [feerate, setFeerate] = useState(localStorage.getItem("feerate"));
    const { mempool } = useContext(MempoolContext);

    const initBox = async () => {
        const [dagRes, hashRes, hashMaxRes, feeRes] = await Promise.allSettled([
            getBlockdagInfo(),
            getHashrate(),
            getHashrateMax(),
            getFeeEstimate(),
            getJiopadInfo()
        ]);

        if (dagRes.status === "fulfilled" && dagRes.value?.virtualDaaScore != null) {
            setVirtualDaaScore(dagRes.value.virtualDaaScore)
            localStorage.setItem("cacheVirtualDaaScore", dagRes.value.virtualDaaScore)
        }
        if (hashRes.status === "fulfilled" && hashRes.value?.hashrate != null) {
            const hps = hashRes.value.hashrate * 1000 * 1000 * 1000 * 1000;
            setHashrate(hps)
            localStorage.setItem("cacheHashrate", hps)
        }
        if (hashMaxRes.status === "fulfilled" && hashMaxRes.value?.hashrate != null) {
            const maxHps = hashMaxRes.value.hashrate * 1000 * 1000 * 1000 * 1000;
            setMaxHashrate(maxHps)
            localStorage.setItem("cacheHashrateMax", maxHps)
            if (hashMaxRes.value.blockheader?.timestamp != null) {
                setMaxHashrateTimestamp(hashMaxRes.value.blockheader.timestamp);
                localStorage.setItem("cacheMaxHashrateTimestamp", hashMaxRes.value.blockheader.timestamp);
            }
        }
        if (feeRes.status === "fulfilled" && feeRes.value?.normalBuckets?.[0]?.feerate != null) {
            setFeerate(feeRes.value.normalBuckets[0].feerate)
            if (feeRes.value.priorityBucket?.feerate != null) {
                localStorage.setItem("feerate", feeRes.value.priorityBucket.feerate)
            }
        }
    }

    useEffect(() => {
        initBox();
        const updateInterval = setInterval(async () => {
            try {
                const [dag_info, hashrateRes] = await Promise.all([getBlockdagInfo(), getHashrate()]);
                if (dag_info?.virtualDaaScore != null) {
                    setVirtualDaaScore(dag_info.virtualDaaScore)
                }
                if (hashrateRes?.hashrate != null) {
                    const hps = hashrateRes.hashrate * 1000 * 1000 * 1000 * 1000;
                    setHashrate(hps)
                    localStorage.setItem("cacheHashrate", hps)
                }
            } catch (_) {}
        }, 2000)

        const updateInterval2 = setInterval(async () => {
            try {
                const [feeEstimate] = await Promise.all([getFeeEstimate(), getJiopadInfo()]);
                if (feeEstimate?.normalBuckets?.[0]?.feerate != null) {
                    setFeerate(feeEstimate.normalBuckets[0].feerate)
                }
                if (feeEstimate?.priorityBucket?.feerate != null) {
                    localStorage.setItem("feerate", feeEstimate.priorityBucket.feerate)
                }
            } catch (_) {}
        }, 2000)

        return (async () => {
            clearInterval(updateInterval)
            clearInterval(updateInterval2)
        })
    }, [])


    useEffect(() => {
        // slowly in- or decrease
        let start = mempoolView;
        let end = mempool;
        let steps = 5;
        let stepSize = (end - start) / (steps - 1);
        let stepsArr = Array.from({ length: steps }, (_, i) => Math.floor(start + i * stepSize));
        var cnt = 0
        var updaterInterval = setInterval(() => {
            // console.log(stepsArr)
            setMempoolView(stepsArr[cnt])

            if (++cnt === stepsArr.length) {
                clearInterval(updaterInterval)
            }
        }, 5)
    }, [mempool])

    useEffect((e) => {
        document.getElementById('feerate').animate([
            // keyframes
            { opacity: '1' },
            { opacity: '0.6' },
            { opacity: '1' },
        ], {
            // timing options
            duration: 300
        });
        document.getElementById('feerateReg').animate([
            // keyframes
            { opacity: '1' },
            { opacity: '0.6' },
            { opacity: '1' },
        ], {
            // timing options
            duration: 300
        });
    }, [feerate])


    useEffect((e) => {
        document.getElementById('virtualDaaScore').animate([
            // keyframes
            { opacity: '1' },
            { opacity: '0.6' },
            { opacity: '1' },
        ], {
            // timing options
            duration: 300
        });
    }, [virtualDaaScore])

    useEffect((e) => {
        document.getElementById('hashrate').animate([
            // keyframes
            { opacity: '1' },
            { opacity: '0.6' },
            { opacity: '1' },
        ], {
            // timing options
            duration: 300
        });
    }, [hashrate])


    function hashrateToStr(inHashrate) {
        if (inHashrate < 1000) {
            return `${(inHashrate / 1).toFixed(2)} H/s`
        } else if (inHashrate < 1000 * 1000) {
            return `${(inHashrate / 1000).toFixed(2)} KH/s`
        } else if (inHashrate < 1000 * 1000 * 1000) {
            return `${(inHashrate / 1000 / 1000).toFixed(2)} MH/s`
        } else if (inHashrate < 1000 * 1000 * 1000 * 1000) {
            return `${(inHashrate / 1000 / 1000 / 1000).toFixed(2)} GH/s`
        } else if (inHashrate < 1000 * 1000 * 1000 * 1000 * 1000) {
            return `${(inHashrate / 1000 / 1000 / 1000 / 1000).toFixed(2)} TH/s`
        } else if (inHashrate < 1000 * 1000 * 1000 * 1000 * 1000 * 1000) {
            return `${(inHashrate / 1000 / 1000 / 1000 / 1000 / 1000).toFixed(2)} PH/s`
        } else {
            return `${(inHashrate / 1000 / 1000 / 1000 / 1000 / 1000 / 1000).toFixed(2)} EH/s`
        }
    }

    return <>
        <div className="cardBox mx-0">
            <table style={{ fontSize: "1rem" }}>
                <tr>
                    <td colSpan='2' className="text-center" style={{ "fontSize": "4rem" }}>
                        <FontAwesomeIcon icon={faDiagramProject} />
                        <div className="cardLight" />
                    </td>
                </tr>
                <tr>
                    <td colSpan="2" className="text-center">
                        <h3>NETWORK INFO</h3>
                    </td>
                </tr>
                <tr>
                    <td className="cardBoxElement">
                        Network name
                    </td>
                    <td className="pt-1 text-nowrap">
                        JIO {process.env.REACT_APP_NETWORK.toUpperCase()}
                    </td>
                </tr>
                <tr>
                    <td className="cardBoxElement">
                        Virtual DAA Score
                    </td>
                    <td className="pt-1 align-top" id="virtualDaaScore">
                        {numberWithCommas(virtualDaaScore)}
                    </td>
                </tr>
                <tr>
                    <td className="cardBoxElement">
                        Hashrate
                    </td>
                    <td className="pt-1" id="hashrate">
                        {hashrateToStr(hashrate)}
                    </td>
                </tr>
                <tr>
                    <td className="cardBoxElement">
                        Max Hashrate
                    </td>
                    <td className="pt-1" id="hashrate">
                        {hashrateToStr(maxHashrate)}
                    </td>
                </tr>
                <tr>
                    <td className="cardBoxElement">Max Hashrate Time</td>
                    <td className="pt-1">
                        <div
                            className="text-start w-100 pe-3 pt-1"
                        >
                            {maxHashrateTimestamp &&
                                moment(maxHashrateTimestamp).format("YYYY-MM-DD HH:mm")}
                        </div>
                    </td>
                </tr>
                <tr>
                    <td className="cardBoxElement">
                        Mempool size
                    </td>
                    <td className="pt-1" id="mempool">
                        {numberWithCommas(mempoolView)}
                    </td>
                </tr>
                <tr>
                    <td className="cardBoxElement">
                        Current Normal Fee
                    </td>
                    <td className="pt-1" id="feerate">
                        {feerate} Sompi / gram
                    </td>
                </tr>
                <tr>
                    <td className="cardBoxElement">
                        Fee for regular TX
                    </td>
                    <td className="pt-1" id="feerateReg">
                        ≈ {feerate > 300 ? (feerate * 3165 / 100000000).toFixed(2) : (feerate * 3165 / 100000000)} {JIO_UNIT}
                    </td>
                </tr>
            </table>
        </div>
    </>
}


export default BlockDAGBox;
