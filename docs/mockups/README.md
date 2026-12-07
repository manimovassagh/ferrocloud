# Cloud console mockups

Mockups of the emulator's web console, after the patterns and tokens of
Cloudscape, AWS's open-source design system (Apache-2.0). Screens 1 to 6
were the plan for [#408](https://github.com/manimovassagh/Ferrodock/issues/408);
7 to 12 are the plan for DynamoDB's pages and the Monitoring tab; 13 to 18
for RDS's pages.

| File | Screen |
| --- | --- |
| `1-buckets.png` | S3's buckets: a table with row selection, an Actions menu, paging, and a notice |
| `2-create-bucket.png` | Create bucket: a full page, the name checked as it's typed |
| `3-create-queue.png` | Create queue: Standard or FIFO, configuration, dead-letter queue |
| `4-delete-modal.png` | Delete: a dialog in the page, typing the name to confirm |
| `5-queue.png`, `6-queue-dark.png` | A queue: details, tabs, and its messages, light and dark |
| `13-databases.png` | RDS's databases: real Postgres, MySQL and MariaDB servers, with status, endpoint, connections and CPU |
| `14-create-database.png` | Create database: engine and version (the image it runs), settings, the password typed or kept in Secrets Manager, the port |
| `15-database.png`, `18-database-dark.png` | A database: its summary, and how to connect from the computer and from containers, light and dark |
| `16-database-monitoring.png` | A database's Monitoring tab: CPU, connections, memory, network, disk and data size, measured from its container |
| `17-database-logs.png` | A database's server log, live from its container |
| `7-tables.png` | DynamoDB's tables: selection, an Actions menu, Create table |
| `8-create-table.png` | Create table: name, partition and sort keys, default or custom settings, indexes |
| `9-explore-items.png` | A table's items: query or scan with filters, then edit, duplicate or delete them |
| `10-create-item.png` | Create item: a form with types, and the same item as DynamoDB JSON |
| `11-table-monitoring.png`, `12-table-monitoring-dark.png` | A table's Monitoring tab: requests, errors, latency, capacity and alarms from CloudWatch, light and dark |
| `13-databases.png` | RDS's databases: real Postgres, MySQL and MariaDB servers, with status, endpoint, connections and CPU |
| `14-create-database.png` | Create database: engine and version (the image it runs), settings, the password typed or kept in Secrets Manager, the port |
| `15-database.png`, `18-database-dark.png` | A database: its summary, and how to connect from the computer and from containers, light and dark |
| `16-database-monitoring.png` | A database's Monitoring tab: CPU, connections, memory, network, disk and data size, measured from its container |
| `17-database-logs.png` | A database's server log, live from its container |

`make.py` writes the pages from one frame and `shell.css`; open them in a
browser, or render them as PNGs with Playwright. The data in them is made
up. They use ferrocloud's own name, logo and icons: no AWS logo, service
icons or typeface.
