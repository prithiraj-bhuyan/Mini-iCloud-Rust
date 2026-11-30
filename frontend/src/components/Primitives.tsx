import type { ReactNode } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import * as Dropdown from "@radix-ui/react-dropdown-menu";
import {
  X,
  FileText,
  FileCode,
  FileArchive,
  File,
  Image,
  Folder,
  MoreHorizontal,
  Download,
  Pencil,
  Trash2,
  GitBranch,
  RotateCcw,
} from "lucide-react";
import { basename, fileKind } from "../lib/files";
import type { CloudFile } from "../types";

export function Modal({
  open,
  onOpenChange,
  title,
  description,
  children,
  className = "",
  closeDisabled = false,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description?: string;
  children: ReactNode;
  className?: string;
  closeDisabled?: boolean;
}) {
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="modal-overlay" />
        <Dialog.Content
          className={`modal ${className}`}
          onEscapeKeyDown={(event) => {
            if (closeDisabled) event.preventDefault();
          }}
          onPointerDownOutside={(event) => {
            if (closeDisabled) event.preventDefault();
          }}
        >
          <div className="modal-heading">
            <div>
              <Dialog.Title>{title}</Dialog.Title>
              <Dialog.Description
                className={description ? "modal-description" : "sr-only"}
              >
                {description || title}
              </Dialog.Description>
            </div>
            <button
              className="icon-button"
              aria-label="Close dialog"
              disabled={closeDisabled}
              onClick={() => onOpenChange(false)}
            >
              <X size={19} />
            </button>
          </div>
          {children}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

export function FileGlyph({
  path,
  large = false,
}: {
  path: string;
  large?: boolean;
}) {
  const kind = fileKind(path),
    Icon = {
      image: Image,
      code: FileCode,
      document: FileText,
      archive: FileArchive,
      file: File,
    }[kind];
  return (
    <span className={`file-glyph ${kind} ${large ? "large" : ""}`}>
      <Icon size={large ? 31 : 21} strokeWidth={1.65} />
    </span>
  );
}
export function FolderGlyph() {
  return (
    <span className="folder-glyph">
      <Folder size={38} strokeWidth={1.25} fill="currentColor" />
    </span>
  );
}
export function EmptyState({
  title,
  description,
  children,
  icon,
}: {
  title: string;
  description: string;
  children?: ReactNode;
  icon?: ReactNode;
}) {
  return (
    <div className="empty-state">
      <div className="empty-orbit">
        <span />
        <span />
        <div>{icon || <Folder size={34} strokeWidth={1.4} />}</div>
      </div>
      <h2>{title}</h2>
      <p>{description}</p>
      {children}
    </div>
  );
}
export function FileMenu({
  file,
  onOpen,
  onDownload,
  onDelete,
  onVersions,
  onRestore,
  disabled,
}: {
  file: CloudFile;
  onOpen: () => void;
  onDownload: () => void;
  onDelete: () => void;
  onVersions: () => void;
  onRestore?: () => void;
  disabled?: boolean;
}) {
  return (
    <Dropdown.Root>
      <Dropdown.Trigger asChild>
        <button
          className="icon-button file-menu-trigger"
          aria-label={`Actions for ${basename(file.path)}`}
          disabled={disabled}
          onClick={(event) => event.stopPropagation()}
        >
          <MoreHorizontal size={19} />
        </button>
      </Dropdown.Trigger>
      <Dropdown.Portal>
        <Dropdown.Content
          className="dropdown-menu"
          align="end"
          sideOffset={7}
          onClick={(event) => event.stopPropagation()}
        >
          {onRestore ? (
            <Dropdown.Item onSelect={onRestore}>
              <RotateCcw size={16} />
              Restore file
            </Dropdown.Item>
          ) : (
            <>
              <Dropdown.Item onSelect={onOpen}>
                <Pencil size={16} />
                Open file
              </Dropdown.Item>
              <Dropdown.Item onSelect={onDownload}>
                <Download size={16} />
                Download
              </Dropdown.Item>
            </>
          )}
          <Dropdown.Item onSelect={onVersions}>
            <GitBranch size={16} />
            Inspect versions
          </Dropdown.Item>
          {!onRestore && (
            <>
              <Dropdown.Separator />
              <Dropdown.Item className="danger" onSelect={onDelete}>
                <Trash2 size={16} />
                Delete file
              </Dropdown.Item>
            </>
          )}
        </Dropdown.Content>
      </Dropdown.Portal>
    </Dropdown.Root>
  );
}
export function UploadMenu({
  files,
  folder,
  disabled,
}: {
  files: () => void;
  folder: () => void;
  disabled?: boolean;
}) {
  return (
    <Dropdown.Root>
      <Dropdown.Trigger asChild>
        <button className="button primary" disabled={disabled}>
          <span className="upload-plus">＋</span> Upload{" "}
          <span className="small-chevron">⌄</span>
        </button>
      </Dropdown.Trigger>
      <Dropdown.Portal>
        <Dropdown.Content className="dropdown-menu" align="end" sideOffset={8}>
          <Dropdown.Item onSelect={files}>
            <File size={16} />
            Upload files
          </Dropdown.Item>
          <Dropdown.Item onSelect={folder}>
            <Folder size={16} />
            Upload a folder
          </Dropdown.Item>
        </Dropdown.Content>
      </Dropdown.Portal>
    </Dropdown.Root>
  );
}
