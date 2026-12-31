# 2025 hourly electricity data

Verified 2026-12-31 against U.S. Energy Information Administration [Form EIA-930 grid data](https://www.eia.gov/electricity/gridmonitor/about). Rows below exclude headers. Hashes cover the exact stored bytes. The half-year downloads are revisable, so the hashes identify the vintage more precisely than a URL alone.

| Committed file | Rows | Columns | SHA-256 |
|---|---:|---:|---|
| [ercot_hourly_2025.csv](ercot_hourly_2025.csv) | 8,760 | 6 | `7ff15391e0ea0ff50f24298d3a98f6972095cd49f5e2ae492b4737e8905de84b` |
| [pjm_hourly_2025.csv](pjm_hourly_2025.csv) | 8,760 | 6 | `3371983e72c79b7cb89eba35afe283fd5b2a920195d5895cc5626bee0bb9aa17` |
| [interchange_2025.csv.gz](interchange_2025.csv.gz) | 175,200 | 4 | `276dd3007575d85eaec6849d7f5cab55671dcd93ba35607198785f4e91080dbf` |

## Source snapshots

| EIA-930 CSV | SHA-256 |
|---|---|
| [Balance, January–June](https://www.eia.gov/electricity/gridmonitor/sixMonthFiles/EIA930_BALANCE_2025_Jan_Jun.csv) | `fac4bb991dfa1dab3b4b35300ccab54ac99be13a40ce91954db8ddafb2816242` |
| [Balance, July–December](https://www.eia.gov/electricity/gridmonitor/sixMonthFiles/EIA930_BALANCE_2025_Jul_Dec.csv) | `1146158b972439db7c7f4cc7d0491e07644ddbf244d03b8ecb44cb2c833d10f1` |
| [Interchange, January–June](https://www.eia.gov/electricity/gridmonitor/sixMonthFiles/EIA930_INTERCHANGE_2025_Jan_Jun.csv) | `26346191ea9b738a166f75eeb3291b16d2863c74c51986c7779e71f194a2c32d` |
| [Interchange, July–December](https://www.eia.gov/electricity/gridmonitor/sixMonthFiles/EIA930_INTERCHANGE_2025_Jul_Dec.csv) | `6e9a627d9266975a65cf6a14f39a532332288d06c0ec1c228200585beecf13be` |

## Balance extracts

The two staged files were copied byte for byte. File modification date was 2026-12-25. Original extraction time could not be confirmed. Every cell was checked against the balance snapshots and the interpolation below.

Filter to ERCO or PJM, sort by UTC hour end and number from zero. To obtain the start of each hour in local standard time, subtract seven hours for ERCO or six for PJM from the UTC end. This gives January 1 00:00 through December 31 23:00, without daylight saving shifts. Use adjusted demand and adjusted wind and solar generation without integrated battery storage, all in MW. The staged files interpolate each of those three series linearly across missing observations.

| Authority | Zero-based indices | Local hour starts | Interpolated hours |
|---|---|---|---:|
| ERCO | 8112–8135 | December 5 00:00–23:00 | 24 |
| PJM | 7343 | November 2 23:00 | 1 |

`vre_mw` is wind plus solar. Annual MWh sum hourly MW times one hour. The CLI does no further interpolation.

## Bilateral interchange

Downloaded 2026-12-31. Select reporters ERCO, MISO, NYIS and PJM. Keep interfaces present for the full reporting year, excluding the partial MISO–SIKE series. Drop PJM–MISO and PJM–NYIS to retain one reporter for each unordered pair. Preserve the signed Interchange (MW) field and blanks. Format UTC Time at End of Hour as `YYYY-MM-DDTHH:00Z`, then sort by UTC end, reporter and neighbor. Uncompressed UTF-8 CSV uses LF endings and has SHA-256 `4cf0d96d1f45e49659ed6b1ee2f25245345be0d909444df0b4a6d3a8fb891c18`.

The 20 series each contain 8,760 rows. Different local reporting boundaries yield 8,761 distinct UTC ends from 2025-01-01 06:00 to 2026-01-01 06:00. There are 1,907 blank MW cells. Dropping 1,712 incomplete timestamps leaves 7,049 complete hours and 140,980 transfers. The stress replay interprets positive MW as reporter to neighbor and reverses negative MW. No observed rights bids, line ratings, or congestion prices are in these files.
