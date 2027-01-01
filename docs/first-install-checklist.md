# Mentat 1.7.1 — first-install checklist

Run this once on a clean Windows account or a second PC before sending the
installer to anyone. It takes about 20 minutes. Tick each line; write down
anything that looks wrong and stop if a **Stop** line fails.

You need: `Mentat_1.7.1_x64-setup.exe` and a folder with a handful of EPUB or
PDF books from the curriculum (five is enough; leave most of the plan unmatched
on purpose).

## 1. Install

- [ ] Double-click the setup file. Windows shows "Windows protected your PC".
      Click **More info**, then **Run anyway**. (Expected: the installer is not
      signed.)
- [ ] The installer finishes without asking for anything unusual.
- [ ] Mentat appears in the Start menu and opens from there.
- [ ] **Stop** if the window never appears or closes at once. Note any message
      and send the log (see "If something goes wrong").

## 2. First launch

- [ ] The app opens on **Welcome to Mentat** with four numbered steps.
- [ ] The "Your data" box shows a vault folder under
      `AppData\Roaming\com.mentat.app\MentatVault`.
- [ ] The sidebar lists Today, Review, Curriculum, Library, Palaces, Progress,
      Settings. There is no Train entry.

## 3. Link books

- [ ] Click **Link my books**. Settings opens.
- [ ] In **Link curriculum files**, click **Scan a folder…** and pick the book
      folder.
- [ ] A list of matches appears. Each line names the right book for its file.
      Lines marked `title+author` or `isbn` are ticked; `title` lines are not.
- [ ] Nothing in the list is an obviously wrong book. Untick any that are.
- [ ] Click **Apply … links**. A message says how many were linked.
- [ ] **Stop** if no matches appear for books that are in the curriculum.

## 4. Read

- [ ] Go to **Today**. It shows a next step on several tracks.
- [ ] On a step whose book you linked, click **Read**. The book opens inside
      the app.
- [ ] Turn a few pages, select a sentence and highlight it, then close the
      reader.
- [ ] Click **Read** again. It reopens where you left off.
- [ ] Click **Done** on that step. The next chapter takes its place.
- [ ] Open **Library**, find a linked book, and click **Open**. It opens in the
      computer's own reader. Click **Reveal**. The folder opens with the file
      selected.
- [ ] On a book with no file, click **Attach file…**. The picker only offers
      document types (no "All files").

## 5. Review

- [ ] In **Settings**, find **Card packs** and import the Koine Greek
      vocabulary pack.
- [ ] Go to **Review**. Cards appear. Grade five of them.
- [ ] Press a grade key twice quickly on one card. Only one grade is recorded
      and the next card appears once.

## 6. Notes and prompts

- [ ] In **Library → Notes**, write a few words in a note and click a
      different note without saving. The app asks before discarding.
- [ ] Delete something small (a note or a highlight). A confirmation appears,
      and choosing **Cancel** keeps it.

## 7. About and settings

- [ ] At the bottom of **Settings**, **About Mentat** shows "Version 1.7.1".
- [ ] Click one of the links in the credits. It opens in the web browser.
- [ ] Click **Show the welcome page**. The welcome page returns.
- [ ] There is no "Training cycles" panel anywhere in Settings.

## 8. Close, reopen, back up

- [ ] Close the app with the window's X.
- [ ] Reopen it. It opens on Today (not the welcome page). The linked books,
      the highlight, the finished chapter and the five reviews are all still
      there.
- [ ] Start Mentat a second time while it is open. No second window appears;
      the first one comes forward.
- [ ] In **Settings → Backups**, at least one snapshot is listed. Click
      **Back up now** and a new one appears.

## 9. Uninstall

- [ ] Uninstall Mentat from Windows Settings → Apps.
- [ ] Check whether the vault folder is still there afterwards, and note the
      answer. (Friends should know whether uninstalling deletes their data.)

## If something goes wrong

Send these two things back:

1. What you clicked and what you saw, in a sentence or two.
2. The log file:
   `C:\Users\<you>\AppData\Local\com.mentat.app\logs\mentat.log`

Nothing in the vault needs to be sent. If the app says the vault is missing or
newer than the app, do not choose "Start new" before reporting it.
