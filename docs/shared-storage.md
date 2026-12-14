# Shared app storage

An app can use one approved folder at a time. In **Settings → Apps → Permissions**, open the app's **Shared storage** page, select **Choose folder**, choose **Documents** or **Downloads**, and confirm an access level. Changing the grant leaves the files where they are.

The host supplies a dedicated shared-storage root and selects the folder for each request. Folder and file names are single lowercase ASCII segments of at most 32 characters, using letters, digits, hyphens and underscores; the first character must be alphanumeric. Reserved Windows device names are rejected. Nested paths, dots and separators are not accepted.

Requests are `list`, `read <name>` or `save <name>\n<data>`. List returns sorted names separated by newlines. Read returns file bytes; save replaces the file and returns an empty response. A folder holds at most 16 files, each at most 256 bytes, with a 4 KiB total. The response itself must fit 256 bytes. Save uses a temporary file in the same folder and renames it after writing; a leftover temporary file from an interruption is replaced by the next save.

The host must keep this root separate from private and system data and prevent other processes from modifying it concurrently. The implementation rejects observed symlinks, directories and names outside the allowed alphabet. Portable path checks alone cannot stop a concurrent symlink swap or identify every hard-link or reparse-point alias; do not expose this service over a root writable by untrusted native processes without platform-specific, handle-relative protections. The FAT-backed device filesystem must be verified before relying on its alias semantics.
