# JioPad Testnet on OCI Always Free

This guide runs a JioPad Testnet 10 node on an OCI Linux VM with Docker Compose. OCI's Ampere A1 Always Free allowance is the practical option for this workload: the free allowance is 1,500 OCPU-hours and 9,000 GB-hours each month, with 200 GB total block volume storage. A 2 OCPU, 12 GB VM uses approximately those compute and memory allowances over a full month. Availability depends on capacity in the tenancy's home region. See [OCI Always Free resources](https://docs.oracle.com/en-us/iaas/Content/FreeTier/freetier_topic-Always_Free_Resources.htm).

## Create the VM

In the OCI Console, create an Ampere A1 Linux VM in the tenancy's home region, using no more than 2 OCPUs and 12 GB memory. Keep total block volumes within 200 GB, including the boot volume. The repository and Docker build need free space as well as the chain data; leave adequate disk headroom.

Assign a public IPv4 address. In the subnet security list or a Network Security Group, allow inbound TCP `16211` from `0.0.0.0/0` for P2P and TCP `22` only from your current public IP for SSH. Do not open `16212`, `17110`, or `17112` publicly. Add equivalent rules to the guest firewall if enabled. OCI security rules and the guest firewall both need to permit the traffic.

Install Docker Engine with the Compose plugin for the VM's Linux distribution, then clone this repository and check out the deployment branch:

```sh
git clone --branch codex/flux-testnet10-bootstrap https://github.com/x-93/rusty-jio.git
cd rusty-jio
```

## Start the initial bootstrap and miner

For the first node, disable DNS seeding and enable mining so the testnet can produce blocks:

```sh
JIOPAD_DISABLE_DNS_SEEDING=true JIOPAD_MINE=true docker compose up -d --build
docker compose logs -f jiopad
```

Compose persists node data in the `jiopad-data` volume and restarts the container after process or VM restarts. Check the local health endpoint from the VM:

```sh
curl --fail http://127.0.0.1:16212/health
```

The P2P port is `16211`. Once the node is running, point its stable public IP or DNS name at a static OCI public IP and use `hostname:16211` as a bootstrap peer on joining nodes. On those nodes, set `JIOPAD_BOOTSTRAP_PEERS=seed.example.net:16211` and leave DNS seeding enabled unless you have a reason to disable it. Keep at least two bootstrap nodes on separate hosts for resilience; one free VM is a test bootstrap, not a highly available service.

## Operations

```sh
docker compose ps
docker compose logs --tail=200 jiopad
docker compose restart jiopad
```

The default Compose file publishes P2P on all interfaces and binds wRPC/gRPC host ports to loopback only. The health endpoint remains internal to the container. Do not expose RPC ports publicly without configuring authentication and access controls. Monitor disk use and back up the `jiopad-data` volume before changing the VM or its storage.

The free allowance has limits and OCI may reclaim Always Free compute instances it determines are idle. This is suitable for a free test node, but it does not guarantee uninterrupted bootstrap availability.
