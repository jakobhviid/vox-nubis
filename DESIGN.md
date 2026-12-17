# DESIGN.md

How Vox Nubis looks: one identity, drawn natively on each platform. The platforms' own guidelines (GNOME's, Apple's)
govern everything this file does not.

## Principles

1. **Native first.** Each edition looks like its platform's own apps: libadwaita on GNOME, AppKit and SwiftUI on the
   Mac. The identity comes from the icon, never from restyling the platform's controls, colours or fonts.
2. **The voice in the cloud is the brand.** A speech bubble is already cloud-shaped: the icon is a cloud that is a
   speech bubble, with a voice in it (a sound wave, or a mouth's arc). Not drawn yet; the maintainer picks it.
3. **Nextcloud's colours, never its shapes** (AGENTS.md, "Hard rules"). Nextcloud's blue may be an accent; its
   three circles, Talk's logo and anything drawn after them are never used, so nothing looks like an official
   Nextcloud app.
4. **Say we are unofficial** wherever the project presents itself (SPEC.md, "The non-affiliation notice").
5. **Measured, not guessed:** every surface works in light and dark, and contrast is checked against WCAG AA
   wherever we choose the colours.

## The icon

To draw before the first release (ROADMAP.md, "First release"), as Verso's are: a script that draws the master SVG,
the Linux icon edge to edge with its symbolic version for the top bar and notifications, and the Mac's in Apple's
rounded square, with a Dev variant. Until then the window uses a stock symbolic icon.

## Words

- The app is **Vox Nubis**, two words, both capitalised, never "VoxNubis" or "Vox" alone in the interface.
- Talk's own words for what it has (conversation, call, participant, note to self), so people coming from Talk's web
  app find the same things under the same names.
- Plain, short sentences; no em-dashes (AGENTS.md).
