// A service's page: what it holds of the kind chosen in the side
// navigation, in a table with a filter. A row opens the record, or the
// service's own page for it (a bucket, a queue).

import Button from "@cloudscape-design/components/button";
import ContentLayout from "@cloudscape-design/components/content-layout";
import Container from "@cloudscape-design/components/container";
import Header from "@cloudscape-design/components/header";
import SpaceBetween from "@cloudscape-design/components/space-between";
import { look } from "./catalog";
import { expanded } from "./format";
import { BROWSERS, Crumbs, openDrawer, tabs } from "./frame";
import { service, useConsole } from "./state";
import type { Item } from "./types";
import { Code, DataTable, Empty, PageHeader } from "./ui";

export function ServicePage({ name }: { name: string }) {
  const known = useConsole();
  const chosen = tabs.use();
  const s = service(name, known);
  if (!s) return <PageHeader title={name} about={known.inventory ? "No such service here." : "Loading…"} />;
  const browser = BROWSERS[name];
  if (s.error) return <PageHeader title={s.title} service={name} about={<span className="bad">{s.error}</span>} />;
  if (!s.listings.length) {
    return (
      <ContentLayout header={<PageHeader title={s.title} service={name} about={look(name).about} />} breadcrumbs={<Crumbs parts={[[s.title, null]]} />}>
        <Container header={<Header>Nothing to list</Header>}>
          <Empty
            title={`${s.title} keeps nothing`}
            line="Each request is answered on its own. Tools call it behind the scenes; try it yourself:"
            command={name === "sts" ? "aws sts get-caller-identity" : `aws ${name} help`}
          />
        </Container>
      </ContentLayout>
    );
  }
  const listing = s.listings[Math.min(chosen[name] ?? 0, s.listings.length - 1)];
  const arn = listing.columns.indexOf("ARN");
  const open = (item: Item) =>
    browser?.open ? browser.open(item) : openDrawer(item.cells[0], <Code>{JSON.stringify(expanded(item.detail), null, 2)}</Code>);
  return (
    <ContentLayout
      header={<PageHeader title={s.title} service={name} about={look(name).about} />}
      breadcrumbs={<Crumbs parts={[[s.title, `#/s/${name}`], [listing.title, null]]} />}
    >
      <SpaceBetween size="l">
        <DataTable<Item>
          key={`${name}/${listing.title}`}
          id={`${name}.${listing.title}`}
          title={listing.title}
          items={listing.items}
          trackBy={(item) => item.cells[0]}
          columns={listing.columns.map((c, i) => ({
            id: String(i),
            header: c,
            cell: (item) => (i === 0 ? <span className="link-like">{item.cells[i]}</span> : i === arn ? <span className="mono">{item.cells[i]}</span> : item.cells[i]),
            sort: (item) => item.cells[i] ?? "",
          }))}
          filterText={(item) => item.cells.join(" ")}
          onOpen={open}
          actions={
            browser?.create ? (
              <Button variant="primary" iconName="add-plus" onClick={() => browser.create?.()}>
                Create {browser.noun ?? "one"}
              </Button>
            ) : undefined
          }
          empty={<Empty title={`No ${listing.title.toLowerCase()} yet`} line="Create one with the AWS CLI, an SDK or Terraform, and it shows up here." />}
        />
      </SpaceBetween>
    </ContentLayout>
  );
}
