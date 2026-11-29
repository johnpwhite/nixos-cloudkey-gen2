{ pkgs, ... }:
{
  cloudkey.display.pages.remote = {
    command = "${pkgs.python3}/bin/python3 ${./display-json-page.py} https://status.example/page.json";
    interval = 60;
    timeout = 5;
  };
}
