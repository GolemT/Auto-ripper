pub fn setup() -> Result<(), anyhow::Error> {
    todo!(
        "Install tailscale, makemkv (different for each OS)

        Windows:
            makemkv download link = https://web.archive.org/web/20260727072135/https://www.makemkv.com/download/Setup_MakeMKV_v1.18.4.exe
                lieber winget  = winget install --id GuinpinSoft.MakeMKV -e

        Linux:
            MakeMKV on linux via flatpak = flatpak install com.makemkv.MakeMKV;

        "
    );
    Ok(())
}
