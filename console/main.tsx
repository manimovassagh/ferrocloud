// The console's start: React with Cloudscape's components, our own font
// and colours, the services' own pages, and routing by the address's #.
//
// Files, one job each:
// - types.ts: the emulator's API's shapes; `Browser` (a service's own pages).
// - state.ts: what's known, kept fresh, and `useConsole()` to read it.
// - aws.ts: calls to the services' JSON and query APIs.
// - format.ts: sizes, times, request bodies laid out.
// - catalog.tsx: how services look: tiles, icons (our own), categories.
// - frame.tsx: the top bar, pinned services, a service's navigation,
//   notices, the panel on the right and dialogs; routing.
// - ui.tsx: shared pieces: page header, table, empty state, dialogs.
// - home.tsx, service.tsx, requests.tsx: Console Home, a service's
//   listings, the request log.
// - s3.tsx, sqs.tsx: those services' pages.
// - dynamodb.tsx, items.tsx: DynamoDB's tables, and a table's items.
// - cloudwatch.tsx, metrics.tsx, alarms.tsx, dashboards.tsx: CloudWatch.
// - graphs.tsx, monitoring.tsx: graphs of metrics; a resource's Monitoring tab.
// - rds.tsx, databases.tsx, database.tsx: RDS's pages.
// - ec2.tsx, instances.tsx, instance.tsx, vpc.tsx: EC2's pages: the
//   Dashboard, AMIs, key pairs and security groups; instances and
//   Launch instance; one instance's page; VPCs, subnets, route tables
//   and internet gateways.
// - style.css: what's ours on top of Cloudscape (tiles, the pins bar,
//   graphs, a few layouts); css.d.ts lets TypeScript import it.

import "@cloudscape-design/global-styles/index-base.css";
import "./style.css";
import { createRoot } from "react-dom/client";
import { Mode, applyMode } from "@cloudscape-design/global-styles";
import { applyTheme } from "@cloudscape-design/components/theming";
import { cloudwatchBrowser } from "./cloudwatch";
import { dynamodbBrowser } from "./dynamodb";
import { ec2Browser } from "./ec2";
import { BROWSERS, Frame, useRoute } from "./frame";
import { Home } from "./home";
import { rdsBrowser } from "./rds";
import { Requests } from "./requests";
import { s3Browser } from "./s3";
import { ServicePage } from "./service";
import { sqsBrowser } from "./sqs";
import { startLoading } from "./state";

BROWSERS.s3 = s3Browser;
BROWSERS.sqs = sqsBrowser;
BROWSERS.dynamodb = dynamodbBrowser;
BROWSERS.cloudwatch = cloudwatchBrowser;
BROWSERS.rds = rdsBrowser;
BROWSERS.ec2 = ec2Browser;

// The system's own fonts, never AWS's typeface.
const SYSTEM = 'system-ui, -apple-system, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif';
const MONO = 'ui-monospace, SFMono-Regular, Menlo, Consolas, "Liberation Mono", monospace';
applyTheme({
  theme: {
    tokens: {
      fontFamilyBase: SYSTEM,
      fontFamilyHeading: SYSTEM,
      fontFamilyDisplay: SYSTEM,
      fontFamilyMonospace: MONO,
    },
  },
});

// Light or dark, as the system is.
const dark = matchMedia("(prefers-color-scheme: dark)");
const followSystem = () => applyMode(dark.matches ? Mode.Dark : Mode.Light);
followSystem();
dark.addEventListener("change", followSystem);

function Page() {
  const route = useRoute();
  let page;
  if (route.page === "requests") page = <Requests key={route.name} filter={route.name} />;
  else if (route.page === "service") {
    const browser = BROWSERS[route.name];
    // A service with its own navigation draws its first page too.
    page = browser?.page && (route.path || browser.nav) ? browser.page(route.path) : <ServicePage key={route.name} name={route.name} />;
  } else page = <Home />;
  return <Frame route={route}>{page}</Frame>;
}

startLoading();
createRoot(document.getElementById("root")!).render(<Page />);
