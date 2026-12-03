class Plantool < Formula
  desc "Research, plan and implement with your coding agent, reviewed in the browser"
  homepage "https://github.com/amritghimire/plantool"
  version "0.1.13"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/amritghimire/plantool/releases/download/0.1.13/plantool-darwin-arm64.tar.gz"
      sha256 "c52899589ed76528913a008a8890b3f662a1d4ac5a819d0b541fa2958986c4c3"
    end
    on_intel do
      url "https://github.com/amritghimire/plantool/releases/download/0.1.13/plantool-darwin-x64.tar.gz"
      sha256 "667ce3506b1f5da144f4f43480ed7adaea48c54be9fdb0cef0979387705f53c7"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/amritghimire/plantool/releases/download/0.1.13/plantool-linux-arm64.tar.gz"
      sha256 "033156eccde2ee9706250f54783960fe05492ef2dc53a954252ffc2a66057f85"
    end
    on_intel do
      url "https://github.com/amritghimire/plantool/releases/download/0.1.13/plantool-linux-x64.tar.gz"
      sha256 "6143cad5a49149cfdd51a3b153a984d614993702a130d2ddb8b4dc10d694817c"
    end
  end

  def install
    bin.install "plantool"
  end

  test do
    assert_match "plantool", shell_output("#{bin}/plantool --version")
  end
end
