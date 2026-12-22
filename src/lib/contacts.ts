import type { Contact } from "../types";

const EMAIL_PATTERN = /^[^\s@<>]+@[^\s@<>]+\.[^\s@<>]+$/;

export function parseContacts(raw: string): Contact[] {
  if (!raw.trim()) {
    return [];
  }
  const result: Contact[] = [];
  for (const piece of raw.split(/[;,]/)) {
    const part = piece.trim();
    if (!part) continue;
    const angled = part.match(/^(.*?)\s*<([^<>]+)>$/);
    let email = (angled ? angled[2] : part).trim();
    let name = angled ? angled[1].trim().replace(/^["']|["']$/g, "") : "";
    email = email.replace(/^mailto:/i, "");
    if (!EMAIL_PATTERN.test(email)) {
      continue;
    }
    if (!name) {
      name = email.split("@")[0];
    }
    if (!result.some((contact) => contact.email.toLowerCase() === email.toLowerCase())) {
      result.push({ name, email });
    }
  }
  return result;
}

export function formatContact(contact: Contact): string {
  const local = contact.email.split("@")[0];
  if (!contact.name || contact.name === local || contact.name === contact.email) {
    return contact.email;
  }
  if (/[",<>]/.test(contact.name)) {
    return `${contact.email}`;
  }
  return `${contact.name} <${contact.email}>`;
}

export function formatContactList(contacts: Contact[]): string {
  const seen = new Set<string>();
  const unique: Contact[] = [];
  for (const contact of contacts) {
    const key = contact.email.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    unique.push(contact);
  }
  return unique.map(formatContact).join(", ");
}

export function contactNames(contacts: Contact[], max = 4): string {
  const names = contacts.map((contact) => contact.name || contact.email);
  if (names.length <= max) {
    return names.join(", ");
  }
  return `${names.slice(0, max).join(", ")} +${names.length - max}`;
}

