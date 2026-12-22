# Map of a trace

Since v0.82 the Traceroute tool draws the trace on a world map, below its
hops (single path and all paths): each hop in the country its address is
registered in, a line from country to country in hop order, the target's
country marked. A sentence under the map says the same for screen readers
and everyone: "Hop 4 in Germany, hops 5–6 in the Netherlands and hop 7 in
the United States (the host)." The JSON of a trace gives the country of
each responder or router (`"country": "DE"`).

The app sends nothing for it: both data files ship with the app
(`app/assets/geo/`) and are read on the phone.

## A hint, not a location

The country of an address is where its block is **registered or announced
from**, not where the router stands. Transit providers number routers in
many countries from one block; a router's address may also be a provider's
"home" country's. So a trace from Almaty to Frankfurt can show a hop in the
United States, and the map says so under it: "take it as a hint". Private
addresses (10/8, 192.168/16, 100.64/10, fc00::/7…), documentation and
reserved ranges have no country and are left out; a NAT64 address
(64:ff9b::/96) is placed by the IPv4 address in it.

Router names often tell more (an airport or city code like `fra`, `ams`,
`ala` in `ae1.core1.fra.example.net`); the hop list shows them.

## Data

| File | Source | Licence | Contents |
|---|---|---|---|
| `ip-countries.bin` (~0.8 MB) | IP to Country Lite by [DB-IP](https://db-ip.com), monthly, as repackaged by [ip-location-db](https://github.com/sapics/ip-location-db) (`dbip-country/`) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/): the app credits "IP Geolocation by DB-IP" under the map and on the Open-source licenses screen | the start of every IPv4 range and IPv6 /64 and its country |
| `world.bin` (~20 KB) | [Natural Earth](https://www.naturalearthdata.com) 1:110m countries (outlines) and 1:10m countries (a label point and English name for each) | public domain | 177 outlines, 250 countries |

`app/tool/geo_data.py` builds both and describes their binary layout
(gzip; IPv4 and IPv6 tables of varint-delta starts with a country index).
Changes to DB-IP's data, as CC BY asks us to say: IPv6 is kept by /64, a
/64 split between countries taking the one that holds most of it. The
eleven countries Natural Earth keeps inside another (French overseas
departments, Svalbard, Cocos Islands…) get a point from the script's own
table. The app reads the files once, off the UI isolate
(`app/lib/trace/geo.dart`), and finds an address by binary search.

Refresh with the monthly dependency run ([dependencies.md](dependencies.md)):

```bash
python3 app/tool/geo_data.py            # downloads, rewrites both files
```

## The map

The Natural Earth projection (Šavrič et al., 2011), zoomed to the countries
of the trace (at least about 30° wide, at most the whole world); the
trace's countries tinted, a curved line between the countries of
successive hops (from each country of one hop to each of the next, for
all paths), a dot per country with its hop numbers placed where it covers
no other dot or label (`app/lib/trace/trace_map.dart`). Drawn by the app,
no tiles: no network, no map provider.

## Not yet

In the [ROADMAP.md](../ROADMAP.md) backlog: the map in a shared image and
in History (they show the hop table), and in the CLI (`hoplens trace`).
City-level data (DB-IP's city lite) would place hops better but is many
times larger.
