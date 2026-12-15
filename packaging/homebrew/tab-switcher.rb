# Template: .github/workflows/release.yml fills in the double-underscore placeholders, drops
# these comment lines and prints the result. Copy it to Casks/tab-switcher.rb in your tap
# (docs/RELEASING.md).
cask "tab-switcher" do
  version "__VERSION__"
  sha256 "__SHA256__"

  url "https://github.com/__OWNER__/__REPO__/releases/download/v#{version}/TabSwitcher-#{version}.dmg",
      verified: "github.com/__OWNER__/__REPO__/"
  name "Tab Switcher"
  desc "Fixes text typed in the wrong keyboard layout"
  homepage "https://__OWNER__.github.io/__REPO__/"

  auto_updates true
  depends_on arch: :arm64
  depends_on macos: ">= :sonoma"

  app "Tab Switcher.app"

  zap trash: [
    "~/Library/Application Support/TABswitcher",
    "~/Library/Caches/io.github.tabswitcher.TABswitcher",
    "~/Library/HTTPStorages/io.github.tabswitcher.TABswitcher",
    "~/Library/Preferences/io.github.tabswitcher.TABswitcher.plist",
  ]
end
