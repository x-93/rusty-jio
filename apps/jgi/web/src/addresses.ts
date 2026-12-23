// Environment variables are used for configuring the application.
// They define the addresses of the 3 components that are targets of queries.
// When omitted, they default to the current origin so JGI works out-of-the-box when mounted under jioscan.

const resolveAddress = (environmentVariableName: string): string => {
    const address = process.env[environmentVariableName];
    if (!address) {
        return window.location.origin;
    }
    const prefix = address.includes("//") ? "" : `${window.location.protocol}//`;
    return `${prefix}${address}`;
};

const apiAddress = resolveAddress("REACT_APP_API_ADDRESS");
const explorerAddress = resolveAddress("REACT_APP_EXPLORER_ADDRESS");
const jioLiveAddress = resolveAddress("REACT_APP_JIO_LIVE_ADDRESS");

export {
    apiAddress,
    explorerAddress,
    jioLiveAddress,
};
