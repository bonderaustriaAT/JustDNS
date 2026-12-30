// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useCallback, useEffect, useRef, useState, type DragEvent } from "react";
import { api, ApiError, type ConnectHost } from "../lib/api";
import { useI18n } from "../lib/i18n";
import styles from "./ConnectFiles.module.css";

export interface SftpEntry {
  name: string;
  isDir: boolean;
  size: number;
  permissions: number;
  modified: number | null;
}

interface Props {
  host: ConnectHost;
  active: boolean;
}

function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(1)} GB`;
}

function formatDate(epoch: number | null): string {
  if (!epoch) return "";
  return new Date(epoch * 1000).toLocaleString();
}

function formatPerm(p: number): string {
  const bits = ["---", "--x", "-w-", "-wx", "r--", "r-x", "rw-", "rwx"];
  return bits[(p >> 6) & 7] + bits[(p >> 3) & 7] + bits[p & 7];
}

export function ConnectFiles({ host, active }: Props) {
  const { t } = useI18n();
  const [path, setPath] = useState("/");
  const [entries, setEntries] = useState<SftpEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [uploading, setUploading] = useState(false);
  const [uploadProgress, setUploadProgress] = useState<string | null>(null);
  const [dragOver, setDragOver] = useState(false);
  const [ctx, setCtx] = useState<{ entry: SftpEntry; x: number; y: number } | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [renameValue, setRenameValue] = useState("");
  const [mkdirOpen, setMkdirOpen] = useState(false);
  const [mkdirValue, setMkdirValue] = useState("");
  const fileInput = useRef<HTMLInputElement>(null);

  const load = useCallback(async (dir: string) => {
    setLoading(true);
    setError(null);
    try {
      const list = await api.sftpList(host.id, dir);
      list.sort((a, b) => {
        if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;
        return a.name.localeCompare(b.name);
      });
      setEntries(list);
      setPath(dir);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  }, [host.id]);

  useEffect(() => { void load("/"); }, [load]);

  function navigate(dir: string) {
    void load(dir);
  }

  function openEntry(entry: SftpEntry) {
    if (entry.isDir) {
      const next = path === "/" ? `/${entry.name}` : `${path}/${entry.name}`;
      navigate(next);
    } else {
      void download(entry.name);
    }
  }

  function goUp() {
    if (path === "/") return;
    const parts = path.split("/").filter(Boolean);
    parts.pop();
    navigate(parts.length ? `/${parts.join("/")}` : "/");
  }

  const breadcrumbs = path === "/" ? ["/"] : ["/", ...path.split("/").filter(Boolean)];

  async function download(name: string) {
    const filePath = path === "/" ? `/${name}` : `${path}/${name}`;
    try {
      const blob = await api.sftpDownload(host.id, filePath);
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = name;
      a.click();
      URL.revokeObjectURL(url);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }

  async function uploadFiles(files: FileList) {
    setUploading(true);
    setError(null);
    try {
      for (let i = 0; i < files.length; i++) {
        setUploadProgress(`${files[i].name} (${i + 1}/${files.length})`);
        await api.sftpUpload(host.id, path, files[i]);
      }
      setUploadProgress(null);
      void load(path);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setUploading(false);
      setUploadProgress(null);
    }
  }

  function handleDrop(e: DragEvent) {
    e.preventDefault();
    setDragOver(false);
    if (e.dataTransfer.files.length) void uploadFiles(e.dataTransfer.files);
  }

  async function deleteEntry(entry: SftpEntry) {
    const full = path === "/" ? `/${entry.name}` : `${path}/${entry.name}`;
    try {
      await api.sftpDelete(host.id, full, entry.isDir);
      void load(path);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
    setCtx(null);
  }

  async function doRename(oldName: string, newName: string) {
    if (!newName || newName === oldName) { setRenaming(null); return; }
    const from = path === "/" ? `/${oldName}` : `${path}/${oldName}`;
    const to = path === "/" ? `/${newName}` : `${path}/${newName}`;
    try {
      await api.sftpRename(host.id, from, to);
      void load(path);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
    setRenaming(null);
  }

  async function doMkdir() {
    if (!mkdirValue.trim()) { setMkdirOpen(false); return; }
    const dir = path === "/" ? `/${mkdirValue.trim()}` : `${path}/${mkdirValue.trim()}`;
    try {
      await api.sftpMkdir(host.id, dir);
      setMkdirOpen(false);
      setMkdirValue("");
      void load(path);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }

  return (
    <div
      className={styles.files}
      hidden={!active}
      onDragOver={(e) => { e.preventDefault(); setDragOver(true); }}
      onDragLeave={() => setDragOver(false)}
      onDrop={handleDrop}
      onClick={() => setCtx(null)}
    >
      <div className={styles.toolbar}>
        <nav className={styles.breadcrumb} aria-label="Pfad">
          {breadcrumbs.map((seg, i) => {
            const targetPath = i === 0 ? "/" : "/" + breadcrumbs.slice(1, i + 1).join("/");
            return (
              <span key={i}>
                {i > 0 ? <span className={styles.sep}>/</span> : null}
                <button
                  type="button"
                  className={styles.crumb}
                  onClick={() => navigate(targetPath)}
                  disabled={targetPath === path}
                >
                  {seg === "/" ? "~" : seg}
                </button>
              </span>
            );
          })}
        </nav>
        <div className={styles.toolbarActions}>
          <button type="button" className={styles.toolBtn} onClick={() => { setMkdirOpen(true); setMkdirValue(""); }}>
            {t("connect.files.newFolder")}
          </button>
          <button type="button" className={styles.toolBtn} onClick={() => fileInput.current?.click()} disabled={uploading}>
            {t("connect.files.upload")}
          </button>
          <button type="button" className={styles.toolBtn} onClick={() => void load(path)}>
            {t("connect.files.refresh")}
          </button>
          <input ref={fileInput} type="file" multiple hidden onChange={(e) => e.target.files && void uploadFiles(e.target.files)} />
        </div>
      </div>

      {error ? <p className={styles.error}>{error}</p> : null}
      {uploadProgress ? <p className={styles.progress}>{t("connect.files.uploading", { name: uploadProgress })}</p> : null}

      {mkdirOpen ? (
        <form className={styles.mkdirForm} onSubmit={(e) => { e.preventDefault(); void doMkdir(); }}>
          <input
            autoFocus
            className={styles.mkdirInput}
            value={mkdirValue}
            onChange={(e) => setMkdirValue(e.target.value)}
            placeholder={t("connect.files.folderName")}
          />
          <button type="submit" className={styles.toolBtn}>{t("connect.files.create")}</button>
          <button type="button" className={styles.toolBtn} onClick={() => setMkdirOpen(false)}>{t("connect.files.cancel")}</button>
        </form>
      ) : null}

      <div className={styles.tableWrap}>
        {dragOver ? <div className={styles.dropOverlay}>{t("connect.files.drop")}</div> : null}
        <table className={styles.table}>
          <thead>
            <tr>
              <th>{t("connect.files.name")}</th>
              <th className={styles.colSize}>{t("connect.files.size")}</th>
              <th className={styles.colDate}>{t("connect.files.modified")}</th>
              <th className={styles.colPerm}>{t("connect.files.permissions")}</th>
            </tr>
          </thead>
          <tbody>
            {loading ? (
              <tr><td colSpan={4} className={styles.center}>{t("connect.files.loading")}</td></tr>
            ) : entries.length === 0 ? (
              <>
                {path !== "/" ? (
                  <tr className={styles.row} onClick={goUp}>
                    <td colSpan={4} className={styles.nameCell}>..</td>
                  </tr>
                ) : null}
                <tr><td colSpan={4} className={styles.center}>{t("connect.files.empty")}</td></tr>
              </>
            ) : (
              <>
                {path !== "/" ? (
                  <tr className={styles.row} onClick={goUp}>
                    <td className={styles.nameCell}>..</td>
                    <td /><td /><td />
                  </tr>
                ) : null}
                {entries.map((entry) => (
                  <tr
                    key={entry.name}
                    className={styles.row}
                    onDoubleClick={() => openEntry(entry)}
                    onContextMenu={(e) => { e.preventDefault(); setCtx({ entry, x: e.clientX, y: e.clientY }); }}
                  >
                    <td className={styles.nameCell}>
                      <span className={styles.icon}>{entry.isDir ? "📁" : "📄"}</span>
                      {renaming === entry.name ? (
                        <input
                          autoFocus
                          className={styles.renameInput}
                          value={renameValue}
                          onChange={(e) => setRenameValue(e.target.value)}
                          onBlur={() => void doRename(entry.name, renameValue)}
                          onKeyDown={(e) => {
                            if (e.key === "Enter") void doRename(entry.name, renameValue);
                            if (e.key === "Escape") setRenaming(null);
                          }}
                        />
                      ) : (
                        <span className={styles.entryName}>{entry.name}</span>
                      )}
                    </td>
                    <td className={styles.colSize}>{entry.isDir ? "" : formatSize(entry.size)}</td>
                    <td className={styles.colDate}>{formatDate(entry.modified)}</td>
                    <td className={styles.colPerm}>{formatPerm(entry.permissions)}</td>
                  </tr>
                ))}
              </>
            )}
          </tbody>
        </table>
      </div>

      {ctx ? (
        <div
          className={styles.ctxMenu}
          style={{ position: "fixed", top: Math.min(ctx.y, window.innerHeight - 200), left: Math.min(ctx.x, window.innerWidth - 180), zIndex: 60 }}
          onClick={(e) => e.stopPropagation()}
        >
          {ctx.entry.isDir ? (
            <button type="button" className={styles.ctxItem} onClick={() => { openEntry(ctx.entry); setCtx(null); }}>
              {t("connect.files.open")}
            </button>
          ) : (
            <button type="button" className={styles.ctxItem} onClick={() => { void download(ctx.entry.name); setCtx(null); }}>
              {t("connect.files.download")}
            </button>
          )}
          <button type="button" className={styles.ctxItem} onClick={() => { setRenaming(ctx.entry.name); setRenameValue(ctx.entry.name); setCtx(null); }}>
            {t("connect.files.rename")}
          </button>
          <button type="button" className={styles.ctxItem} data-danger onClick={() => void deleteEntry(ctx.entry)}>
            {t("connect.files.delete")}
          </button>
        </div>
      ) : null}
    </div>
  );
}
