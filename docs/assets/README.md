# Assets

| File | Used for |
| --- | --- |
| `social-preview.png` | The repository's social preview (Settings → General → Social preview), 1280×640. GitHub only shows that setting once the repository is public. |
| `discovery-releaser.png` | The logo of the `discovery-releaser` GitHub App (the release bot; see `docs/maintainers.md`), 1024×1024. Badge background `#1A1342`. |
| `discovery-reviewer.png` | The logo of the `discovery-reviewer` GitHub App (open-code-review's comments and approvals; see `.github/workflows/open-code-review.yml`), 1024×1024. |

Each PNG is rendered from the HTML file with the same name. The colors come from Ollie's palette
(navy `#1A1342`, violet gradient `#7076FF` → `#A678F7`, mint `#7FD9C0`). To re-render after an
edit, with Chrome installed:

```bash
chrome="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"   # or google-chrome on Linux
"$chrome" --headless=new --hide-scrollbars --force-device-scale-factor=1 \
  --window-size=1280,640 --screenshot=docs/assets/social-preview.png "file://$PWD/docs/assets/social-preview.html"
"$chrome" --headless=new --hide-scrollbars --force-device-scale-factor=1 \
  --window-size=1024,1024 --screenshot=docs/assets/discovery-releaser.png "file://$PWD/docs/assets/discovery-releaser.html"
"$chrome" --headless=new --hide-scrollbars --force-device-scale-factor=1 \
  --window-size=1024,1024 --screenshot=docs/assets/discovery-reviewer.png "file://$PWD/docs/assets/discovery-reviewer.html"
```
