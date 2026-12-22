# Third-party notices

Windhover is open source under the MIT License. See [LICENSE](LICENSE). The components below keep their own licenses.

## Application dependencies

Windhover is built with open-source packages installed through Cargo and npm, including Tauri, React, `rusqlite`, `async-imap`, `mailparse`, `lettre`, `@tanstack/react-virtual` and `dompurify`. Each dependency remains under its own license; full license texts and package metadata are available in `node_modules` and in the Cargo registry used to build the project.

## Glass material

The Liquid Glass theme renders its glass with **Glisse** (`glisse`, https://github.com/0kzh/glisse), Copyright (c) 2026 Kelvin Zhang, MIT License. The full license text ships in `node_modules/glisse/LICENSE`, and follows:

> MIT License
> 
> Copyright (c) 2026 Kelvin Zhang
> 
> Permission is hereby granted, free of charge, to any person obtaining a copy
> of this software and associated documentation files (the "Software"), to deal
> in the Software without restriction, including without limitation the rights
> to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
> copies of the Software, and to permit persons to whom the Software is
> furnished to do so, subject to the following conditions:
> 
> The above copyright notice and this permission notice shall be included in all
> copies or substantial portions of the Software.
> 
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
> IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
> FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
> AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
> LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
> OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
> SOFTWARE.

## Fonts

Windhover self-hosts three variable font families through the Fontsource npm packages:

- **Manrope** (`@fontsource-variable/manrope`), SIL Open Font License 1.1
- **Newsreader** (`@fontsource-variable/newsreader`), SIL Open Font License 1.1
- **JetBrains Mono** (`@fontsource-variable/jetbrains-mono`), SIL Open Font License 1.1

## Icons

Interface icons come from **Phosphor Icons** through `@phosphor-icons/react`, MIT License.

## Themes and visual assets

All Windhover theme palettes, ambient gradients, theme preview graphics, app icon and logo are original assets created for this project. Apart from Glisse, no third-party theme presets, images or UI kits are bundled. Windhover's Liquid Glass theme uses the Glisse library (above) with original CSS and tokens. It is not Apple's official framework, code or artwork, and it is not endorsed by Apple.
