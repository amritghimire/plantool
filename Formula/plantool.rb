class Plantool < Formula
  desc "Research, plan and implement with your coding agent, reviewed in the browser"
  homepage "https://github.com/amritghimire/plantool"
  version "0.1.17"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/amritghimire/plantool/releases/download/0.1.17/plantool-darwin-arm64.tar.gz"
      sha256 "9f7519f3cdc0644ee80f10c99027b08505262424e503acbe7030519ab6a6ae28"
    end
    on_intel do
      url "https://github.com/amritghimire/plantool/releases/download/0.1.17/plantool-darwin-x64.tar.gz"
      sha256 "b6298ed5c0b3ca513e69d87cf096f8958726f611f1d64e968b54e49f0c721162"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/amritghimire/plantool/releases/download/0.1.17/plantool-linux-arm64.tar.gz"
      sha256 "95651e4bc14c757b431318e785a6cce2ee876765200788760589296aa54413c5"
    end
    on_intel do
      url "https://github.com/amritghimire/plantool/releases/download/0.1.17/plantool-linux-x64.tar.gz"
      sha256 "8b251bcd051bf44c0d0ccdf099cc8d7055b581ff70e1fec2d37343f9558d4de5"
    end
  end

  def install
    bin.install "plantool"
  end

  test do
    assert_match "plantool", shell_output("#{bin}/plantool --version")
  end
end
