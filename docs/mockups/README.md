# Cloud console mockups

Mockups of the emulator's web console, after the patterns and tokens of
Cloudscape, AWS's open-source design system (Apache-2.0). Screens 1 to 6
were the plan for [#408](https://github.com/manimovassagh/Ferrodock/issues/408);
7 to 12 are the plan for DynamoDB's pages and the Monitoring tab; 19 to
23 for CloudWatch's own pages.

| File | Screen |
| --- | --- |
| `1-buckets.png` | S3's buckets: a table with row selection, an Actions menu, paging, and a notice |
| `2-create-bucket.png` | Create bucket: a full page, the name checked as it's typed |
| `3-create-queue.png` | Create queue: Standard or FIFO, configuration, dead-letter queue |
| `4-delete-modal.png` | Delete: a dialog in the page, typing the name to confirm |
| `5-queue.png`, `6-queue-dark.png` | A queue: details, tabs, and its messages, light and dark |
| `7-tables.png` | DynamoDB's tables: selection, an Actions menu, Create table |
| `8-create-table.png` | Create table: name, partition and sort keys, default or custom settings, indexes |
| `9-explore-items.png` | A table's items: query or scan with filters, then edit, duplicate or delete them |
| `10-create-item.png` | Create item: a form with types, and the same item as DynamoDB JSON |
| `11-table-monitoring.png`, `12-table-monitoring-dark.png` | A table's Monitoring tab: requests, errors, latency, capacity and alarms from CloudWatch, light and dark |
| `19-cloudwatch-overview.png`, `23-cloudwatch-overview-dark.png` | CloudWatch's Overview: alarms now, requests and errors, each service's numbers with small graphs, the busiest resources |
| `20-cloudwatch-metrics.png` | Metrics: namespaces, metrics found by name or dimension, the chosen ones graphed together |
| `21-cloudwatch-alarms.png` | Alarms: their states, and one alarm's data with its threshold and history |
| `22-cloudwatch-dashboard.png` | A dashboard: its metric widgets drawn as graphs |

`make.py` writes the pages from one frame and `shell.css`; open them in a
browser, or render them as PNGs with Playwright. The data in them is made
up. They use ferrocloud's own name, logo and icons: no AWS logo, service
icons or typeface.
