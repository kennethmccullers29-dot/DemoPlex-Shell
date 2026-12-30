# LongDays

A desktop for Windows 11 in the style of the Longhorn "Days" concept: a taskbar, Start, a sidebar and a file window. It runs on top of
Windows, as a normal program, and changes no setting that outlives it. Quit WacOS first: both want the edges of the screen.

```powershell
cargo run --release
```

- **Start at sign-in:** `start-at-sign-in.ps1` makes the task "LongDays" in Task Scheduler, as WacOS does it, for the list of Startup apps makes programs
  wait. The desktop comes at once, with nothing before it. The task starts `target\release\longdays.exe`, so the project must
  stay where it is, and `cargo clean` removes the program. To end that: `schtasks /delete /tn "LongDays"`.
- **Quit:** Ctrl+Alt+Shift+Q, or "Exit LongDays" in Start.
- **The Windows taskbar is missing:** `longdays --restore`. This is only needed if all of its processes were killed at once.
- **Sidebar:** its X hides it, and the round button at the right end of the taskbar brings it back. "Options" opens "Add or Remove Bar Tiles" (`src/tiles.rs`),
  where "Properties" opens the pins or the note in the text editor and "pin a folder" adds one. Folders can also be dropped on the sidebar.
  Tiles are dragged up and down with the mouse, from anywhere on them. `order = ...` in `pins.txt` keeps that.
- **City and My Account in the sidebar:** the city tile shows the time in a city, Seattle at first; a click chooses another one. `city = name | time zone`
  in `pins.txt` takes any city, with the name that Windows has for its time zone. My Account shows the picture and the name of the user, and
  a click locks the computer or logs off. If the screen is too low for all tiles, some are left out.
- **Music list:** a click on the player in the sidebar lets a list of the songs in my Music fly out (`src/flyout.rs`). A click plays one,
  the arrow chooses which songs, and the music goes on when the list is closed.
- **my Mail:** the page behind "Mail" in the file window (`src/files/mail.rs`) reads Gmail over IMAP (`src/post.rs`), encrypted by
  Windows. The user signs in there with an app password from Google, which is kept in the Credential Manager of Windows as
  "LongDays Mail". Mail is only held in memory. Letters are shown as text, and "open in Gmail" shows the rest. Delete moves to
  the trash, never further. See `docs/mail.png`, with demo letters.
- **New Mail Message:** writing, replying and forwarding open a window of their own (`src/write.rs`). It sends over SMTP
  (`src/send.rs`) with the same password, and keeps drafts in Gmail. A letter is never sent twice by itself: if the connection ends at
  the last moment, the window says to look in Sent Messages. Files can be dropped on it, up to 18 MB. A double click on a letter in
  Drafts goes on with it. Without an account, the usual mail program opens. See `docs/write.png`.
- **my Contacts:** the page behind "Contacts" in the file window (`src/files/people.rs`) adds, changes and deletes people. Leaving
  it keeps what was typed, "Cancel" does not. See `docs/contacts.png`, with demo people. A click on someone in the sidebar shows
  their card (`src/flyout/card.rs`), with the last letters from them and ways to reach them.
- **Mail in the sidebar:** the unread letters of that inbox, looked for every 15 seconds. Without an account, the tile shows what the
  mail program announces with a notification (`src/mail.rs`), so that program must send notifications to Windows.
- **Calendar in the sidebar:** the appointments of today and tomorrow from the calendar of MSN Explorer (`src/agenda.rs`). A mark is beside what goes on
  now, and what is over is pale. A click opens the calendar with that appointment chosen.
- **Balloons:** what programs announce comes in balloons at the lower right (`src/balloons.rs`), up to three, for six seconds or as long as
  the mouse is on them. A click opens the message, the cross closes the balloon, and the arrow has "No more balloons from ..." and the
  way back (`quiet = id | name` in `pins.txt`). Meanwhile the pop-ups of Windows are moved off the screen; no setting is changed. "Do not
  disturb" and full screen work as always. Calls, alarms and reminders stay with Windows, for only its buttons answer them, and so does
  everything if Windows doesn't let us read the notifications or isn't in English. A picture comes from my Contacts if the name is the
  same, else it is the icon of the program. There is no field to reply in. See `docs/balloons.png`, with made-up messages.
- **Folders from everywhere:** a folder that any program opens comes up in our file window, with the file chosen for "Show in folder"
  (`src/folders.rs`). As WacOS does it, the shell makes itself the program for folders, drives and Windows key + E while it runs (under
  `HKCU\Software\Classes`: `Directory`, `Drive`, and `opennewwindow` of Explorer's class), so the Explorer isn't started. What another program has set
  there stays. "Show in folder" asks the Explorer itself: the piece `folders` keeps that window out of sight, opens the place here and closes it. All is
  put back when the shell ends, or with `longdays --restore`. The Recycle Bin, phones, archives and the control panel stay with Windows. So does
  a folder that is opened with Shift held down, or with "Open this place in Windows Explorer" in the Help menu. The same menu turns all of it off.
- **my Login Screen:** in the Help menu of the file window and in my Control Panel (`src/login.rs`, or `longdays login`). It shows which login is
  on and has buttons for the trial, for keeping it and for going back, in place of the `.cmd` files. It needs `../longhorn-login`, built.
- **my Fluxer:** a client for [fluxer.com](https://fluxer.com) (`src/fluxer.rs`, after `docs/mockups/discord.html`), in Start and with
  `longdays fluxer`. It is not made by Fluxer, which [allows other clients](https://fluxer.com/help/third-party-clients). "Get a Code" shows a
  code that you enter on Fluxer's own page, so no password is ever typed here. The key it gets is in the Credential Manager of Windows
  ("LongDays Fluxer"); "Sign Out" ends it at Fluxer too, as does User Settings, Devices there. Messages are only held in memory.
  Communities (slabs of glass with their picture or letters), channels, members, private messages, friends and their requests, replies, reactions,
  pictures, files and links work. Pictures are only loaded from Fluxer's own server. Own messages have "Edit" (or the key Up) and "Delete" (two
  clicks). Files come with the folder beside the field, by dropping them on the window or with Ctrl+V, up to ten of 25 MB. After an @, names are
  offered. Bold, slanted, quotes, code and hidden words are shown (`src/fluxer/words.rs`). "Join..." takes an invite, or a friend's name with
  its number. Private messages and those that call you make a balloon, also while the window is closed (`src/fluxer/ring.rs`): for that, the
  piece `balloons` keeps a connection of its own, so Fluxer may show you as online while the shell runs. "No more balloons from my Fluxer" in
  the arrow of a balloon ends that connection. Threads that you are in are
  below their channel; "Show Threads" lists all of a channel, "Thread" beside a message begins one about it, and "Join Thread" or "Leave Thread"
  is above. Forums list their posts, by label if you like, and "New Post" writes one. Not there: voice, leaving a community, removing a friend,
  private threads of your own, and closing, renaming or pinning a thread. What Fluxer sends is in
  `src/fluxer/state.rs`, the connection in `src/fluxer/link.rs` and `src/web.rs`; the tests use a pretend server (`src/fluxer/pretend.rs`), and
  `cargo test fluxer_answers -- --ignored` asks the real one without an account. See `docs/fluxer.png`, with made-up people.
- **Folding tasks:** the round arrow beside "view tasks", "enjoy music" and the other headings at the left folds away what is below it, until the window closes.
- **Pictures by album:** "Group by album" in my Pictures & Videos shows every folder with pictures, and every album, as a clear folder with a number on it (`src/files/rolls.rs`).
- **File Properties:** "Properties" in the file window, also with Alt+Enter (`src/properties.rs`, or `longdays properties file...`). It shows the file with its details, and
  changes the name, "Read-only", "Hidden" and what is orange. Songs keep that themselves, and so do documents if Windows can write it, which needs Office for
  those of Word. All else is kept in `pictures.txt` beside the pins. "more from Windows" opens the usual window, for security and versions. Drives, and more than 50
  files at once, open that one directly. "Properties" in the menu of desktop icons opens ours too, but not with Alt+Enter or for the Recycle Bin.
- **Pins:** `%APPDATA%\LongDays\pins.txt` has the contacts (`person = name | mail or link | phone | job | birthday | picture | chat link`), folders, programs, hidden tiles, their order and the news feed. The note is `note.txt` beside it.
- **News:** read from NPR twice an hour, unless the tile is hidden. `news = address` in `pins.txt` takes another RSS feed.
- **Taskbar buttons:** resting the mouse on one shows live pictures of all windows of its group (`src/preview.rs`), also of minimized ones, each with a cross that closes it. A right click
  has "Restore", "Minimize", "Maximize", "Close", and "Close all" for programs with several windows (`windows_list::menu`). Windows of programs
  that run as administrator can't be closed from here, for Windows doesn't let other programs do that.
- **New programs:** Start puts the newest one below the large programs, on a white light with a red star, and marks the others under
  "All Programs", until they are opened or for two weeks (`src/fresh.rs`). `%APPDATA%\LongDays\programs.txt` has what was there before.
- **Programs in Start:** right-click one under "All Programs" to pin or unpin it. Free places show the most used ones; the first three are large. In `pins.txt`,
  `app = Discord | Communication` also sets the second line. The first two `folder` lines there take the places of "My Downloads" and "My Videos".

- **File window:** opens from my Documents, my Pictures, my Music and pinned folders, or with `longdays files [folder]`. Copying, moving,
  deleting (to the Recycle Bin) and the menu of a right click are those of Windows. Undo takes back what was done in that window, not in Explorer,
  which stays the program for folders everywhere else. Hidden files are not shown. It stays open when the shell ends.

- **Search:** the magnifier opens the page of 2002 (`src/files/search.rs`) with the files that were opened last and shortcuts to searches, pages
  and settings. Files are found by their name, in the folders of the user; contacts that fit are shown above them. "Look in my Mail" and "Look in
  the internet" (Google, in the browser) take the words along. See `docs/search.png`, with demo files.
- **Favorites:** the star opens the list (`src/files/favorites.rs`): folders, files, searches, pages and websites. A right click pins one to the
  bar at the top, as far as there is room there, changes or deletes it. The labels on that bar are beside the icons or, as in 2002, below them:
  "View", or a right click on the bar's icons, switches that for all windows. They are the lines `favorite`, `bar` and `folder` of `pins.txt`; folders
  are also in the sidebar.
  What is pinned to the bar is drawn in blue, as in 2002; the list has the colors. A website shows a small picture of its page, taken when it is added and again with each visit, and kept in `%APPDATA%\LongDays\sites` until the
  favorite is deleted. Home, Search, Mail, Contacts and my Music can go off the bar: right-click one, or the star to put it back (`hide = bar Home` in `pins.txt`).
- **The web in the file window:** type an address or what to search for into the address bar, or open "Web Explorer" in Start (`src/files/site.rs`,
  `src/browse.rs`). Pages are shown by WebView2, the engine of Edge that Windows 11 has. Back and Forward go through folders and pages alike, and
  "Add to Favorites" takes pages too. What you sign in to is kept in `%LOCALAPPDATA%\LongDays\Browser`, apart from Edge and Chrome. A link to a new window
  opens a window of ours, downloads go to the usual folder, and "Open in your usual browser" is in the Help menu. There are no tabs and no extensions.
  Pages blend into the window (`src/browse.js`): white behind a page and white bands become the paper of the window, the edges fade, and dark pages keep their colors.
- **MSN Explorer:** in Start, or `longdays msn` (`src/files/msn.rs`), after the visuals of 2002. Its bar is drawn anew in `docs/mockups/msn-bar.html`. Its first page (`src/files/msn.html`)
  is made here and has today's stories from the feeds of the BBC. So are Entertainment, Music & Radio, Money, Shopping and Learning & Research, all in
  `src/files/msn-page.html`. Music & Radio is reached by the links on the pages; it shows the newest albums of my Music, and its stories come from the Guardian.
  Learning & Research follows its own visual: a field with an encyclopedia, a dictionary and an atlas behind it, a "learning zone", a small picture show and a fact for each day.
  The calendar (`src/files/msn-calendar.html`, from the links) keeps appointments and to-dos in `%APPDATA%\LongDays\calendar.json` (`src/agenda.rs`) and
  nowhere else. An appointment is on one day; there are no reminders and nothing repeats.
  "Email" opens my Mail and "People & Chat" my Contacts; other links lead to today's MSN, Bing and other websites. It searches with Bing, the file window with Google.
- **my Programs:** Start, "All Programs", "Show as a page" (`src/files/programs.rs`), after "my Programs & Services" of 2002. The programs are
  sorted into categories by words in their names, the list `WORDS` in `src/apps.rs`; what fits nowhere is under "More Programs". Manuals and
  websites that programs put into Start are left out. How often and when they were used is what Explorer counts, so what this shell starts may
  be missing there. The arrow on a tile pins the program to Start.
- **my Control Panel:** "Control Panel" in Start (`src/files/panel.rs`), after "my Network Connections" of 2002, for that demo has none. It
  leads to pages of the settings of Windows by category, and below them are all items of the control panel of Windows. It changes nothing
  itself. See `docs/control-panel.png`.
- **my Documents:** the page that my Documents opens (`src/files/documents.rs`), after the screen of 2002. It shows texts, spreadsheets
  and presentations in my Documents and all folders in it by project, which is the first folder they are in. A group shows one row until
  "show all". The page of a text is drawn from the file; of others it is the picture that Windows has, or else their type. "New
  Document" makes an empty text. "E-mail Document" needs the account of my Mail. "View as folder" shows the plain folder, with
  all other files. See `docs/documents.png`, with demo files.
- **my Pictures & Videos:** the page that my Pictures opens (`src/files/pictures.rs`). It shows what is in my Pictures, my Videos and the folders
  in them by the day it was taken, or changed if a file doesn't say. Enter or a double click fills the screen; there, the arrows, Space and Esc
  work. Words are looked for in names of files and of their folders, in keywords and in comments. "View as folder" shows the plain folder.
  Keywords, comments and albums (`src/notes.rs`, `src/files/albums.rs`) are in `%APPDATA%\LongDays\pictures.txt`: the photos stay
  untouched, so other programs don't see them. An album only lists its pictures, and follows them when they are renamed or moved here.
  "Edit" (`src/files/edits.rs`, `src/retouch.rs`) saves a new file beside the original, as a JPEG unless it was a PNG. "Import from a camera"
  (`src/files/import.rs`, `src/camera.rs`) copies from cameras, phones, memory cards and folders into a folder of my Pictures for each event,
  which ends where nothing was taken for five hours. It never changes or deletes anything on the device. "Share Pictures" needs the
  account of my Mail. See `docs/pictures.png`, `docs/albums.png`, `docs/album.png`, `docs/edit-pictures.png` and `docs/import.png`, with demo pictures.
- **my Music:** the page that my Music opens (`src/files/music.rs`). It shows albums, artists, genres, songs and playlists from the files in my
  Music, and at the top the album that is chosen or what is playing, here or in another app such as Spotify. Songs play in the window
  (`src/player.rs`) until it is closed. Playlists are `.m3u8` files in my Music, and how often songs were played is in
  `%APPDATA%\LongDays\played.txt`. See `docs/music.png`, with demo songs.
  The glass slab (`src/cube.rs`, `src/cube.wgsl`) sways at 30 frames a second while its window is in use, and turns once around for
  another cover. It stands still if animations are off in the settings of Windows. See `docs/music-cube.png`.
- **Soundslike:** "Find songs like this one" in my Music (`src/files/alike.rs`, `docs/soundslike.png`). What is chosen, or what plays, stands in the
  middle, and around it the albums that sound like it, the nearer the more alike. A click on one puts it in the middle, the line at the bottom sets how
  long the list is, and "Save this list" makes a playlist of it. How songs sound is measured on this computer from 25 seconds of each file
  (`src/sounds.rs`) and remembered in `%APPDATA%\LongDays\sounds.txt`; nothing is sent anywhere,
  unless "Online contents" is chosen under "Get recommendation from": then ListenBrainz gets the name of the artist in the middle, and the
  covers come from the Cover Art Archive (`src/online.rs`). That music can't be played here; "Listen on the web" opens the page of the album. The moods in "Find music by" come from the same.
- **Media Player:** the small player of 2002 (`src/media.rs`, `docs/media-player.png`), in Start as "my Media Player", or "Open Media Player" in my Music,
  which goes on with the song that is playing there. The needle and the three numbers show the minutes of the song (click or drag there to move in it), the
  knob is the volume, also by wheel and by the up and down keys. The bars come from the song file itself (`src/spectrum.rs`), not from the speakers.
- **Menus:** `src/menus.rs` draws them after the user's design, in the file window and in place of the menus of Windows in all programs, as
  WacOS does it. Nothing is put into those programs: their menu stays open but unseen, and gets what is chosen in the copy. Menus that a
  program draws itself stay as they are: browsers, programs that run as administrator, and menus with entries that have no text. Icons are left out.
  The desktop and Explorer of Windows 11 also draw their own first menu, unless the classic one is on. That is a setting of Windows, made by hand
  on 2026-12-26, which stays when the shell ends: `reg add "HKCU\Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\InprocServer32" /ve /t REG_SZ /f`,
  then restart Explorer. To undo it: `reg delete "HKCU\Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}" /f`, and restart Explorer.
- Windows of the shell swing in from the left as they open, are drawn into their button in the taskbar when minimized, and fan
  out of it again, as in the videos of the concept. Closing, changing to the full size, and Start, which the videos don't show,
  move to match (`src/stage.rs`, `src/stage.wgsl`). For that time the window is empty, and a see-through window as large as the
  screen shows its picture. The button of a new window flashes, the sidebar slides, and menus and pages fade in. Windows of
  other programs keep the animations of Windows. All of it is off if animations are off in the settings of Windows.
- In the file window (`src/files/moves.rs`), files glide to their new places row after row when their order, size or view changes, a new one flies
  in from the right, and what is gone fades. The left column, the preview and the banners slide open, pages come from the side to which one goes, the wheel
  scrolls softly, and the picture before slides off the next one. In my Pictures by month, a small picture under the pointer is shown larger.
  As my Stuff opens, the laptop glides in and the groups follow, which is not from the videos.

One program, eight processes: the parent (`src/parent.rs`) starts the taskbar (`bar.rs`), Start (`start.rs`) and the
sidebar (`side.rs`), the music list (`flyout.rs`), the menus (`menus.rs`), the balloons (`balloons.rs`), the watcher for folders (`folders.rs`) and the previews (`preview.rs`), restarts one that crashes, and brings the Windows taskbar back at the end. If the parent itself is
killed, the taskbar piece does that.

All follow the user's Figma design: the pictures in `assets/` are cut from it at twice the
size. `mail-page.png` (the icons of my Mail), `mail-parts.png`, `files-documents.png` (the banner of my Documents), `files-search.png` (the page for searches) and `files-2002.png` come from the original demo at its single size. In the last one are the globe, magnifier, notes and star at the top of the file
window, and in my Stuff the laptop, the three stacks, the DVD drive and the network globe,
and on the page for pictures the three small icons. The font is Libre Franklin (`assets/LibreFranklin-OFL.txt`).

Not there yet: icons of the notification area, more than one screen.
