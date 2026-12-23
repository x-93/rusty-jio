let SOCKET_SERVER = process.env.REACT_APP_WS_SERVER || process.env.WS_SERVER || "ws://localhost:8080";
let SUFFIX = ""
let API_SERVER = process.env.REACT_APP_API_SERVER || "http://localhost:8080"
let ADDRESS_PREFIX = "jio:"
let JIO_UNIT = "JIO"

let BPS = 1


switch (process.env.REACT_APP_NETWORK) {
    case "testnet-10":
        ADDRESS_PREFIX = "jiotest:"
        SUFFIX = " TN10"
        JIO_UNIT = "TKAS"
        break;
    case "testnet-11":
        ADDRESS_PREFIX = "jiotest:"
        SUFFIX = " TN11"
        JIO_UNIT = "TKAS"
        BPS = 10
        break;
    case "devnet":
    case "jio-devnet":
        ADDRESS_PREFIX = "jiotest:"
        SUFFIX = " DEVNET"
        JIO_UNIT = "DJIO"
        break;

    // mainnet
    default:
        break;
}

export { SOCKET_SERVER, SUFFIX, API_SERVER, ADDRESS_PREFIX, BPS, JIO_UNIT }
