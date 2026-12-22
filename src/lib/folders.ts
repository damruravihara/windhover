export interface FolderDef {
  id: string;
  label: string;
}

export const PRIMARY_VIEWS: FolderDef[] = [
  { id: "inbox", label: "Inbox" },
  { id: "starred", label: "Starred" },
  { id: "sent", label: "Sent" },
  { id: "drafts", label: "Drafts" },
];

export const MORE_VIEWS: FolderDef[] = [
  { id: "archive", label: "Archive" },
  { id: "junk", label: "Junk" },
  { id: "trash", label: "Trash" },
];

export const ALL_VIEWS: FolderDef[] = [...PRIMARY_VIEWS, ...MORE_VIEWS];

export function labelName(id: string): string {
  return id.charAt(0).toUpperCase() + id.slice(1);
}

export function viewTitle(view: string): string {
  if (view.startsWith("folder:")) {
    // The server name is shown until the folder list supplies a nicer one.
    return view.slice("folder:".length).split(/[/.]/).pop() || "Folder";
  }
  if (view.startsWith("label:")) {
    return labelName(view.slice("label:".length));
  }
  return ALL_VIEWS.find((entry) => entry.id === view)?.label ?? "Mail";
}

export function viewDescription(view: string): string {
  switch (view) {
    case "inbox":
      return "Messages from people and places that matter.";
    case "starred":
      return "Things you want to come back to.";
    case "sent":
      return "Messages you have sent.";
    case "drafts":
      return "Notes that are not quite ready to leave.";
    case "archive":
      return "Out of the way, still within reach.";
    case "junk":
      return "Messages the server thought were suspicious.";
    case "trash":
      return "Recently removed messages.";
    default:
      if (view.startsWith("folder:")) return "One of your folders.";
      return view.startsWith("label:")
        ? "A quieter corner for related mail."
        : "Your mail.";
  }
}

