// S3's pages: a bucket's folders and objects, with upload (a button or
// files dropped on the page), download and delete, and Create bucket. It
// goes through S3's own API (unsigned requests are S3's), so what it does
// shows in the request log like any other tool's.
// Pages: #/s/s3/<bucket>/<folder/>.

import { useCallback, useEffect, useRef, useState } from "react";
import Box from "@cloudscape-design/components/box";
import Button from "@cloudscape-design/components/button";
import ContentLayout from "@cloudscape-design/components/content-layout";
import FormField from "@cloudscape-design/components/form-field";
import Input from "@cloudscape-design/components/input";
import SpaceBetween from "@cloudscape-design/components/space-between";
import { Icon } from "./catalog";
import { bytes, plural } from "./format";
import { Crumbs, closeDrawer, notice, openDrawer, openModal } from "./frame";
import { refreshNow, service, useConsole } from "./state";
import type { Browser } from "./types";
import { DataTable, Empty, Facts, FormModal, PageHeader, confirmDanger } from "./ui";

/** The most keys S3 lists at once. */
const PAGE = 1000;

interface S3Object {
  key: string;
  size: number;
  modified: string;
  etag: string;
}

/** A row of a folder: a subfolder, or an object. */
type Row = { folder: string } | { object: S3Object };

/** `a/b c/d.txt` as a URL path, each part encoded and the slashes kept. */
function keyPath(key: string): string {
  return key.split("/").map(encodeURIComponent).join("/");
}

function objectUrl(bucket: string, key: string): string {
  return `/${encodeURIComponent(bucket)}/${keyPath(key)}`;
}

function folderHref(bucket: string, prefix: string): string {
  return `#/s/s3/${encodeURIComponent(bucket)}/${keyPath(prefix)}`;
}

/** Sends a request to S3, and says what went wrong when it fails. */
async function s3(method: string, path: string, body?: BodyInit, headers?: HeadersInit): Promise<Response> {
  const response = await fetch(path, { method, body, headers, cache: "no-store" });
  if (!response.ok) {
    const text = await response.text();
    const message = /<Message>([^<]*)<\/Message>/.exec(text);
    throw new Error(message ? message[1] : `${method} ${path}: ${response.status}`);
  }
  return response;
}

/** One page of a folder: its subfolders and objects. */
async function listFolder(bucket: string, prefix: string, token: string | null) {
  const query = new URLSearchParams({ "list-type": "2", delimiter: "/", prefix, "max-keys": String(PAGE) });
  if (token) query.set("continuation-token", token);
  const response = await s3("GET", `/${encodeURIComponent(bucket)}?${query}`);
  const doc = new DOMParser().parseFromString(await response.text(), "application/xml");
  const text = (el: Element | Document, tag: string) => el.getElementsByTagName(tag)[0]?.textContent ?? "";
  return {
    folders: [...doc.getElementsByTagName("CommonPrefixes")].map((el) => text(el, "Prefix")),
    objects: [...doc.getElementsByTagName("Contents")].map(
      (el): S3Object => ({
        key: text(el, "Key"),
        size: Number(text(el, "Size")),
        modified: text(el, "LastModified"),
        etag: text(el, "ETag"),
      }),
    ),
    next: text(doc, "IsTruncated") === "true" ? text(doc, "NextContinuationToken") : null,
  };
}

function ObjectPanel({ bucket, object, type, reload }: { bucket: string; object: S3Object; type: string; reload(): void }) {
  const url = objectUrl(bucket, object.key);
  const name = object.key.split("/").pop() ?? object.key;
  const remove = () =>
    confirmDanger({
      title: `Delete ${name}?`,
      warning: `The object ${object.key} (${bytes(object.size)}) is deleted. This can't be undone.`,
      action: "Delete object",
      run: async () => {
        await s3("DELETE", url);
        closeDrawer();
        notice(`Deleted ${object.key}`);
        reload();
      },
    });
  return (
    <SpaceBetween size="m">
      <Facts
        items={[
          ["Key", object.key],
          ["Size", `${bytes(object.size)} (${object.size.toLocaleString()} bytes)`],
          ["Modified", object.modified],
          ["ETag", <span className="mono">{object.etag}</span>],
          ["Type", type],
          ["URL", <span className="mono">{location.origin + url}</span>],
        ]}
      />
      <SpaceBetween direction="horizontal" size="xs">
        <Button variant="primary" iconName="download" href={url} download={name}>
          Download
        </Button>
        <Button iconName="remove" onClick={remove}>
          Delete
        </Button>
      </SpaceBetween>
    </SpaceBetween>
  );
}

/** Shows an object on the right: what it is, Download and Delete. */
async function openObject(bucket: string, object: S3Object, reload: () => void): Promise<void> {
  const name = object.key.split("/").pop() ?? object.key;
  openDrawer(name, <ObjectPanel bucket={bucket} object={object} type="" reload={reload} />);
  try {
    const head = await s3("HEAD", objectUrl(bucket, object.key));
    openDrawer(name, <ObjectPanel bucket={bucket} object={object} type={head.headers.get("content-type") ?? ""} reload={reload} />);
  } catch {
    // The facts from the listing are enough.
  }
}

/** A bucket's object count and size from the inventory, as one string. */
function usage(bucket: string): string {
  const row = service("s3")?.listings[0]?.items.find((i) => i.cells[0] === bucket);
  return row ? `${row.cells[1]}/${row.detail.size}` : "";
}

/** Files dragged onto the page go to `upload`, with an overlay meanwhile. */
function useDrop(upload: (files: File[]) => void): boolean {
  const [over, setOver] = useState(false);
  const take = useRef(upload);
  take.current = upload;
  useEffect(() => {
    let depth = 0;
    const hasFiles = (e: DragEvent) => Boolean(e.dataTransfer && [...e.dataTransfer.types].includes("Files"));
    const enter = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      depth += 1;
      setOver(true);
    };
    const leave = () => {
      depth = Math.max(0, depth - 1);
      if (!depth) setOver(false);
    };
    const overIt = (e: DragEvent) => {
      if (hasFiles(e)) e.preventDefault();
    };
    const drop = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      e.preventDefault();
      depth = 0;
      setOver(false);
      if (e.dataTransfer?.files.length) take.current([...e.dataTransfer.files]);
    };
    addEventListener("dragenter", enter);
    addEventListener("dragleave", leave);
    addEventListener("dragover", overIt);
    addEventListener("drop", drop);
    return () => {
      removeEventListener("dragenter", enter);
      removeEventListener("dragleave", leave);
      removeEventListener("dragover", overIt);
      removeEventListener("drop", drop);
    };
  }, []);
  return over;
}

/** A bucket's folder: `path` is `<bucket>/<folder/>`, as in the address. */
function BucketPage({ path }: { path: string }) {
  const [bucketPart, ...rest] = path.split("/");
  const bucket = decodeURIComponent(bucketPart);
  const prefix = rest.map(decodeURIComponent).join("/");
  // Drawn again on new data, to notice the bucket changed.
  useConsole();
  const [folders, setFolders] = useState<string[]>([]);
  const [objects, setObjects] = useState<S3Object[]>([]);
  const [next, setNext] = useState<string | null>(null);
  const [problem, setProblem] = useState("");
  const [loading, setLoading] = useState(true);
  const [status, setStatus] = useState("");
  const picker = useRef<HTMLInputElement>(null);

  const load = useCallback(
    async (more: string | null) => {
      try {
        const page = await listFolder(bucket, prefix, more);
        setFolders((was) => (more ? was.concat(page.folders) : page.folders));
        setObjects((was) => (more ? was.concat(page.objects) : page.objects));
        setNext(page.next);
        setProblem("");
      } catch (e) {
        setFolders([]);
        setObjects([]);
        setNext(null);
        setProblem((e as Error).message);
      }
      setLoading(false);
      setStatus("");
    },
    [bucket, prefix],
  );

  // List again when the bucket's count or size changes (the CLI wrote
  // something), not on every refresh: this page's own requests are
  // logged too.
  const seen = usage(bucket);
  useEffect(() => {
    void load(null);
  }, [load, seen]);

  const upload = async (files: File[]) => {
    for (const [i, file] of files.entries()) {
      setStatus(`Uploading ${file.name} (${i + 1} of ${files.length})…`);
      try {
        await s3("PUT", objectUrl(bucket, prefix + file.name), file, file.type ? { "content-type": file.type } : {});
      } catch (e) {
        notice(`${file.name}: ${(e as Error).message}`, "bad");
      }
    }
    notice(`Uploaded ${plural(files.length, "file")}`);
    refreshNow();
    void load(null);
  };
  const dropping = useDrop((files) => void upload(files));

  const parts = prefix.split("/").filter(Boolean);
  const rows: Row[] = [...folders.map((folder) => ({ folder })), ...objects.map((object) => ({ object }))];
  const counted = [folders.length && plural(folders.length, "folder"), plural(objects.length, "object")].filter(Boolean).join(" · ");
  const nameOf = (r: Row) => ("folder" in r ? r.folder : r.object.key).slice(prefix.length);
  return (
    <ContentLayout
      header={<PageHeader title={parts.length ? parts[parts.length - 1] : bucket} service="s3" about={status || (problem ? "" : `${counted}${next ? " so far" : ""}`)} />}
      breadcrumbs={
        <Crumbs
          parts={[
            ["S3", "#/s/s3"],
            ["Buckets", "#/s/s3"],
            [bucket, parts.length ? folderHref(bucket, "") : null],
            ...parts.map((part, i): [string, string | null] => [part, i < parts.length - 1 ? folderHref(bucket, parts.slice(0, i + 1).join("/") + "/") : null]),
          ]}
        />
      }
    >
      {dropping ? (
        <div className="drop">
          <div>
            <Icon name="upload" size={34} />
            Drop to upload here
          </div>
        </div>
      ) : null}
      <DataTable<Row>
        key={path}
        id="s3.objects"
        title="Objects"
        counter={`(${rows.length}${next ? "+" : ""})`}
        description="Drop files anywhere on the page to upload them."
        items={rows}
        loading={loading}
        trackBy={(r) => ("folder" in r ? r.folder : r.object.key)}
        columns={[
          {
            id: "name",
            header: "Name",
            cell: (r) => (
              <span className={`name-cell ${"folder" in r ? "folder" : ""}`}>
                <Icon name={"folder" in r ? "folder" : "file"} size={17} />
                {nameOf(r)}
              </span>
            ),
            sort: nameOf,
          },
          { id: "size", header: "Size", cell: (r) => ("folder" in r ? "—" : bytes(r.object.size)), sort: (r) => ("folder" in r ? -1 : r.object.size) },
          { id: "modified", header: "Last modified", cell: (r) => ("folder" in r ? "" : <span className="mono">{r.object.modified}</span>), sort: (r) => ("folder" in r ? "" : r.object.modified) },
          { id: "etag", header: "ETag", cell: (r) => ("folder" in r ? "" : <span className="mono">{r.object.etag}</span>), hidden: true },
        ]}
        filterText={nameOf}
        filterPlaceholder="Find objects by name"
        onOpen={(r) => {
          if ("folder" in r) location.hash = folderHref(bucket, r.folder);
          else void openObject(bucket, r.object, () => void load(null));
        }}
        actions={
          <>
            <Button iconName="refresh" ariaLabel="Refresh" onClick={() => void load(null)} />
            <Button variant="primary" iconName="upload" onClick={() => picker.current?.click()}>
              Upload
            </Button>
            <input
              ref={picker}
              type="file"
              multiple
              hidden
              onChange={(e) => {
                const files = [...(e.target.files ?? [])];
                e.target.value = "";
                void upload(files);
              }}
            />
          </>
        }
        footer={
          next ? (
            <Box textAlign="center">
              <Button variant="link" onClick={() => void load(next)}>
                Show more
              </Button>
            </Box>
          ) : undefined
        }
        empty={
          problem ? (
            <Empty title={problem} />
          ) : (
            <Empty title="This folder is empty" line="Drop files here, click Upload, or copy one in:" command={`aws s3 cp ./file.txt s3://${bucket}/${prefix}`} />
          )
        }
      />
    </ContentLayout>
  );
}

/** What's wrong with a bucket name, by S3's rules, or null. */
export function bucketNameProblem(name: string): string | null {
  if (name.length < 3 || name.length > 63) return "Bucket names are 3 to 63 characters long.";
  if (!/^[a-z0-9.-]+$/.test(name)) return "Bucket names can use only lowercase letters, numbers, dots (.) and hyphens (-).";
  if (!/^[a-z0-9].*[a-z0-9]$/.test(name)) return "Bucket names start and end with a letter or a number.";
  if (name.includes("..")) return "Bucket names can't have two dots in a row.";
  if (/^\d+\.\d+\.\d+\.\d+$/.test(name)) return "Bucket names can't look like an IP address.";
  return null;
}

function NewBucket({ close }: { close(): void }) {
  const [name, setName] = useState("");
  const problem = name ? bucketNameProblem(name.trim()) : null;
  return (
    <FormModal
      title="Create bucket"
      action="Create bucket"
      disabled={!name || Boolean(problem)}
      close={close}
      confirm={async () => {
        const bucket = name.trim();
        await s3("PUT", `/${encodeURIComponent(bucket)}`);
        notice(`Created bucket ${bucket}`);
        refreshNow();
        location.hash = `#/s/s3/${encodeURIComponent(bucket)}/`;
      }}
    >
      <FormField
        label="Bucket name"
        errorText={problem}
        constraintText="3 to 63 characters: lowercase letters, numbers, dots (.) and hyphens (-), starting and ending with a letter or number."
      >
        <Input value={name} onChange={({ detail }) => setName(detail.value)} placeholder="my-bucket" autoFocus ariaLabel="Bucket name" />
      </FormField>
    </FormModal>
  );
}

export const s3Browser: Browser = {
  noun: "bucket",
  open: (item) => (location.hash = `#/s/s3/${encodeURIComponent(item.cells[0])}/`),
  page: (path) => <BucketPage key={path} path={path} />,
  create: () => openModal((close) => <NewBucket close={close} />),
};
