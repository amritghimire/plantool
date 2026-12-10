class Plantool < Formula
  desc "Research, plan and implement with your coding agent, reviewed in the browser"
  homepage "https://github.com/amritghimire/plantool"
  version "0.1.15"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/amritghimire/plantool/releases/download/0.1.15/plantool-darwin-arm64.tar.gz"
      sha256 "640d86c7f458ea085e5c37a248ba61ff5444ca1cbc0b3c648d08c38960def64a"
    end
    on_intel do
      url "https://github.com/amritghimire/plantool/releases/download/0.1.15/plantool-darwin-x64.tar.gz"
      sha256 "2edb9f749aeacfed7a2bb6bd7ff2648989dacb5efe9ff71811ce9d09c88a2252"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/amritghimire/plantool/releases/download/0.1.15/plantool-linux-arm64.tar.gz"
      sha256 "dcd5d6d7add19aafe7db6a9ea7f022bd0938f0c36980435f03f136902c21cd8a"
    end
    on_intel do
      url "https://github.com/amritghimire/plantool/releases/download/0.1.15/plantool-linux-x64.tar.gz"
      sha256 "0872017374f48bc9329445a29ab28847e2e04dfc87a8649c0d36ef0fa0958923"
    end
  end

  def install
    bin.install "plantool"
  end

  test do
    assert_match "plantool", shell_output("#{bin}/plantool --version")
  end
end
