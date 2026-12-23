import { faCoins } from '@fortawesome/free-solid-svg-icons';
import { FontAwesomeIcon } from '@fortawesome/react-fontawesome';
import moment from 'moment';
import { useEffect, useState } from "react";
import { numberWithCommas } from "../helper";
import { getBlockReward, getCoinSupply, getHalving } from '../jio-api-client';
import { JIO_UNIT } from "../explorer_constants";


const CBox = () => {
    const [circCoins, setCircCoins] = useState("-");
    const [maxCoins, setMaxCoins] = useState(null);
    const [blockReward, setBlockReward] = useState("-");
    const [halvingDate, setHalvingDate] = useState("-");
    const [halvingAmount, setHalvingAmount] = useState("-");

    const initBox = async () => {
        if (localStorage.getItem("cacheCircCoins")) {
            setCircCoins(localStorage.getItem("cacheCircCoins"))
        }

        if (localStorage.getItem("cacheBlockReward")) {
            setBlockReward(localStorage.getItem("cacheBlockReward"))
        }

        if (localStorage.getItem("cacheHalvingDate")) {
            setHalvingDate(localStorage.getItem("cacheHalvingDate"))
        }

        if (localStorage.getItem("cacheHalvingAmount")) {
            setHalvingAmount(localStorage.getItem("cacheHalvingAmount"))
        }


        const coinSupplyResp = await getCoinSupply()
        fetchBlockReward();

        getHalving().then((d) => {
            if (d.nextHalvingTimestamp) {
                const formatted = moment(d.nextHalvingTimestamp * 1000).format("YYYY-MM-DD HH:mm");
                setHalvingDate(formatted);
                localStorage.setItem("cacheHalvingDate", formatted);
            }
            if (d.nextHalvingAmount != null) {
                const amt = Number(d.nextHalvingAmount).toFixed(2);
                setHalvingAmount(amt);
                localStorage.setItem("cacheHalvingAmount", amt);
            }
        }).catch(() => {});

        if (coinSupplyResp?.circulatingSupply != null) {
            const circ = Math.round(Number(coinSupplyResp.circulatingSupply) / 100000000);
            setCircCoins(circ);
            localStorage.setItem("cacheCircCoins", circ);
        }
        if (coinSupplyResp?.maxSupply != null) {
            setMaxCoins(Math.round(Number(coinSupplyResp.maxSupply) / 100000000));
        }
    }

    useEffect(() => {
        initBox();

        const updateCircCoins = setInterval(async () => {

            const coinSupplyResp = await getCoinSupply()
            if (coinSupplyResp?.circulatingSupply != null) {
                setCircCoins(Math.round(Number(coinSupplyResp.circulatingSupply) / 100000000))
            }
            if (coinSupplyResp?.maxSupply != null) {
                setMaxCoins(Math.round(Number(coinSupplyResp.maxSupply) / 100000000))
            }

        }, 10000)


        return async () => {
            clearInterval(updateCircCoins)
        };
    }, [])

    async function fetchBlockReward() {
        await getBlockReward()
            .then(d => {
                if (d?.blockreward != null) {
                    const r = Number(d.blockreward).toFixed(2);
                    setBlockReward(r);
                    localStorage.setItem("cacheBlockReward", r);
                }
            })
            .catch(err => console.log("Error", err))
    }


    useEffect(() => {
        document.getElementById('coins').animate([
            // keyframes
            { opacity: '1' },
            { opacity: '0.6' },
            { opacity: '1' },
        ], {
            // timing options
            duration: 300
        });
    }, [circCoins])


    return <>
        <div className="cardBox mx-0">
            <table style={{ fontSize: "1rem" }}>
                <tr>
                    <td colSpan='2' className="text-center" style={{ "fontSize": "4rem" }}>
                        <FontAwesomeIcon icon={faCoins} />
                        <div id="light1" className="cardLight" />
                    </td>
                </tr>
                <tr>
                    <td colSpan="2" className="text-center">
                        <h3>Coin supply</h3>
                    </td>
                </tr>
                <tr>
                    <td className="cardBoxElement align-top">
                        Total
                    </td>
                    <td className="">
                        <div id="coins">{numberWithCommas(circCoins)} {JIO_UNIT}
                        </div>
                    </td>
                </tr>
                <tr>
                    <td className="cardBoxElement align-top">Max <span className="approx">(approx.)</span></td>
                    <td className="pt-1">{maxCoins ? `${numberWithCommas(maxCoins)} ${JIO_UNIT}` : `-`}</td>
                </tr>
                <tr>
                    <td className="cardBoxElement align-top">Mined</td>
                    <td className="pt-1">{maxCoins && typeof circCoins === 'number' ? `${(circCoins / maxCoins * 100).toFixed(2)} %` : '-'}</td>
                </tr>
                <tr>
                    <td className="cardBoxElement align-top">Block reward</td>
                    <td className="pt-1">{`${blockReward} ${JIO_UNIT}`}</td>
                </tr>
                <tr>
                    <td className="cardBoxElement align-top">Reward reduction
                        {/* <OverlayTrigger overlay={<Tooltip id="halvinginfo">Here is some information about the chromatic halving..</Tooltip>}>
                            <span>
                            <FaInfoCircle />
                            </span>
                        </OverlayTrigger> */}
                    </td>
                    <td className="pt-1">
                        {halvingDate}<br />
                        <div className="text-end w-100 pe-3 pt-1" style={{ fontSize: "small" }}>to {halvingAmount} {JIO_UNIT}</div>
                    </td>
                </tr>
            </table>
        </div>
    </>
}


export default CBox
