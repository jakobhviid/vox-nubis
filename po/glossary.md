# Glossary

The terms that read the same wherever they show: Vox Nubis's own names, Nextcloud Talk's, the platforms', and the
interface's verbs. A translation uses them as written here, in the form its sentence needs; a word not here follows
the language's style guide (`style/<language>.md`, and `style/README.md` for how a translation is made). Each language
has a column; a new language adds one, and its style guide gives the evidence for the choices that needed it.

The platforms' terms and the interface's verbs are Verso's (its `po/glossary.md`), so the two apps say the same thing
the same way. Where GNOME or Apple names a thing, the column holds that name as their own translation writes it, so a
person finds what the text points to. The Danish column rests on Apple's Danish, GNOME's Danish catalogs (gnome-shell,
gnome-control-center, gtk, libadwaita, and the chat apps Fractal and Polari, in [GNOME's
projects](https://gitlab.gnome.org/GNOME)) and Verso's Danish; `style/da.md` says where they disagree and why.
Nextcloud's own translations are not a source (AGENTS.md: their clients are GPL and AGPL).

Danish nouns are given in the singular, with the plural where it is irregular; a title takes sentence case, and a word
in running text is lower case unless it names a place (`style/da.md`).

## Names that are never translated

| English | What it is | da |
|---|---|---|
| Vox Nubis | The app, on every platform | Vox Nubis (a sentence that needs its genitive is turned: `ikonet for Vox Nubis`) |
| Nextcloud, Nextcloud Talk, Talk | The server, its chat and call app, and Talk's web app | Unchanged (`din Nextcloud`) |
| Nextcloud GmbH | The company, in the non-affiliation notice | Unchanged |
| High Performance Backend, Client Push | Nextcloud's servers for calls and for updates, by their names | Unchanged |
| Deck | Nextcloud's boards, by name | Deck (`Deck-kort`) |
| RNNoise | The noise suppressor, by name | RNNoise |
| GNOME, KDE Plasma, AppIndicator, Flatpak | The platforms' and their parts' product names | Unchanged |
| @all | What one types to mention everyone | @all |

## Talk's terms, and Vox Nubis's

| English | In Vox Nubis | da |
|---|---|---|
| Conversation | A chat with one person or a group, with its call | Samtale |
| One-to-one conversation | A conversation between two people | Samtale mellem jer to |
| Group conversation | A conversation for several people | Gruppesamtale |
| Open conversation | One that people on the server can find and join without an invitation (never the verb) | Åben samtale |
| Public conversation | One that guests join by its link | Offentlig samtale |
| Message | A message in a conversation | Besked (plural `beskeder`) |
| Voice message | A recorded message | Talebesked |
| Draft | A typed and unsent message; a poll not yet published | Kladde |
| Thread | Replies gathered under a first message | Tråd (`tråden`, `tråde`) |
| Reply | An answer to a message, and the action | Svar (plural `svar`); Svar (the button) |
| Reaction, React | An emoji given to a message or in a call | Reaktion; Reager |
| Mention, mentioned | A message that names one with `@` | Omtale; omtalt (`du er omtalt`) |
| Pin, Unpin | A message kept at the top of its conversation; a tile kept on a call's stage | Fastgør (context `verb`); Frigør; fastgjort |
| Unread | A message or conversation not read yet | Ulæst (plural `ulæste`) |
| Mark as Read, Mark as Unread | The conversation menu's items | Marker som læst; Marker som ulæst |
| Favorite, Favorites | A conversation kept at the top of the list | Favorit; Favoritter |
| Archive, Unarchive, Archived | A conversation moved out of the list, and back | Arkiver (context `verb`); Fjern fra arkiv; Arkiveret |
| Call | A call in a conversation | Opkald (plural `opkald`) |
| Audio call, video call | A call started with or without the camera | Lydopkald; videoopkald |
| Join, Leave | Taking part in a call or a conversation, and leaving it | Deltag; Forlad (`Forlad opkald`, `Forlad samtale`) |
| Answer, Decline | An incoming call's buttons | Besvar; Afvis |
| Missed call | A call nobody answered | Ubesvaret opkald |
| End Call for Everyone | A moderator's way to end a call | Afslut opkald for alle |
| Mute, Unmute | The microphone off and on | Slå lyden fra; Slå lyden til |
| Raise Hand, Lower Hand | Asking to speak in a call | Ræk hånden op; Tag hånden ned |
| Share Screen, shared screen | Showing one's screen in a call | Del skærm; delt skærm |
| Tile | A participant's picture in a call | Felt |
| Stage | The large place in the middle of a call | Scene (`på scenen`) |
| Grid, Speaker View | A call's layouts | Gitter; Talervisning |
| Breakout rooms, main room | Smaller conversations split off a conversation for a while | Grupperum (plural `grupperum`); hovedrummet |
| Lobby | Where others wait until a moderator lets them in | Lobby (`lobbyen`) |
| Participant | Someone in a conversation | Deltager |
| Moderator, Owner | Who may change a conversation; who made it | Moderator; Ejer |
| Guest | Someone without an account, who joins by a link | Gæst (plural `gæster`) |
| User | Someone with an account on the server | Bruger |
| Team | A Nextcloud team, a circle of people | Team |
| Group | A group of the server's users | Gruppe |
| Ban, Unban, Banned | Keeping someone out of a conversation | Udeluk; Ophæv udelukkelse; Udelukket |
| Permissions | What participants may do | Tilladelser |
| Poll, Vote | A question with answers to vote on | Afstemning; Stem |
| Shared Items | Pictures, files, links and polls shared in a conversation | Delt indhold |
| Scheduled message | A message set to be sent later | Planlagt besked |
| Reminder, Remind Me | A notification that brings a message back | Påmindelse; Påmind mig |
| Status, status message | Online, Away and the rest; the emoji and words others see | Status; statusbesked |
| Online, Away, Busy, Do Not Disturb, Invisible, Offline | The statuses | Online; Ikke til stede; Optaget; Forstyr ikke; Usynlig; Offline |
| Read-Only | A conversation nobody can write in | Skrivebeskyttet |
| Message Expiration | How long until messages disappear | Udløb af beskeder |
| Recording | A call recorded by the server | Optagelse; Optager (the mark) |
| Live Transcription | The server's captions of what is said | Livetransskription |
| App password | The password Nextcloud makes for one app alone | Appadgangskode |
| Server | The Nextcloud server | Server (`serveren`; `serveradresse`) |
| Certificate, fingerprint, trust | A server's TLS certificate | Certifikat; fingeraftryk; stol på, betroet |

## The platforms' terms

| English | Where | da |
|---|---|---|
| Top bar, Top Bar Icon | GNOME's bar at the top of the screen, and Vox Nubis's icon in it | Toppanel (`i toppanelet`); Ikon i toppanelet |
| System tray | KDE Plasma's tray | Statusområde (`i statusområdet`) |
| Application launcher, task manager | KDE Plasma's menu of apps and its panel of windows | Programstarter; opgavelinje |
| App grid, dash, window switcher | GNOME's list of apps, its dock, and Alt+Tab's switcher | Programgitter; favoritområde; vinduesskifter |
| Settings (GNOME), its Apps page | The system's settings, where an app's permissions are | Indstillinger; Programmer (`Indstillinger, Programmer`) |
| Settings, Preferences (Vox Nubis's) | The app's own settings | Indstillinger |
| Keyboard Shortcuts | Keys for commands | Tastaturgenveje |
| Notification | A message from the system's notifications | Notifikation |
| Keyring | Where the sign-in is kept | Nøglering |
| Desktop portal | The part of the desktop that lets a person pick an app or a file | Skrivebordsportal |
| App | Any app, Vox Nubis included | App (plural `apps`; `appen`) |
| Browser | The web browser | Browser |
| System Settings, Privacy & Security, Login Items & Extensions | macOS's settings and the pages Vox Nubis points to | Systemindstillinger; Anonymitet & sikkerhed; Login-emner og udvidelser |
| Menu bar, menu bar item | macOS's bar at the top of the screen, and Vox Nubis's cloud in it | Menulinje (`i menulinjen`); emne i menulinjen |
| Dock, app switcher, Space | macOS's dock, Command-Tab's switcher, and Mission Control's desktops | Dock; appskifteren; skrivebord |
| Keychain | Where the Mac keeps the sign-in | Nøglering (`i nøgleringen`) |
| Focus, Control Center | macOS's Focus, and where its Mic Mode is chosen | Fokus; Kontrolcenter |
| Downloads, Photos | The Downloads folder, and the Photos library | Overførsler; Fotos |
| Quick Look, Open With, Share… | Finder's ways with a file | Kvikvis; Åbn med; Del… |
| Done | The button that closes a sheet or the find bar | Udført |
| Return, Space (keys) | Keys named in a tooltip | Retur; Mellemrum |

## The interface's verbs

| English | da |
|---|---|
| Share | Del |
| Copy Link, Copy Text | Kopier link; Kopier tekst |
| Open in Browser | Åbn i browser |
| Delete, Remove | Slet; Fjern |
| Edit, Rename | Rediger; Omdøb |
| Cancel, Discard | Annuller; Kassér |
| Undo | Fortryd |
| Open, Close | Åbn; Luk |
| Save, Save As | Gem; Gem som |
| Quit {app} | Afslut {app} |
| Sign In, Sign Out | Log ind; Log ud |
| Search | Søg |
| Send, Forward | Send; Videresend |
| Retry, Try Again | Prøv igen |
| Set, Change | Angiv; Skift |
| Clear | Ryd |
| Allow | Tillad |
