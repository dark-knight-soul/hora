# Возвращает ключ подписи обновлений Hora из резервной копии (новый компьютер, переустановка Windows).
#   powershell -ExecutionPolicy Bypass -File tools\restore-signing-key.ps1 D:\флешка\hora-key-backup.bin
# Копию делает tools\sign-release.ps1 -Backup. Сам update-key.bin с другого компьютера не подойдёт:
# он зашифрован DPAPI, и открыть его может только та учётная запись Windows, которая его создала.
# Ключ ставится, только если он — пара к открытому ключу в src\update.rs: с чужим ключом
# установленные копии не примут обновление. На экран ключ не выводится, копия остаётся на месте.
param([Parameter(Mandatory = $true)][string]$Backup)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Security, System.Core
$dir = Join-Path $env:USERPROFILE ".hora-signing"
$file = Join-Path $dir "update-key.bin"
if (Test-Path -LiteralPath $file) { throw "Ключ уже есть: $file. Не перезаписываю." }

$priv = [IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $Backup).ProviderPath)
# BCRYPT_ECCPRIVATE_BLOB для P-256: «ECS2», длина 32, затем X, Y и закрытое число — всего 104 байта
if ($priv.Length -ne 104 -or [Text.Encoding]::ASCII.GetString($priv, 0, 4) -ne 'ECS2') {
    throw "Это не резервная копия ключа (нужен файл на 104 байта от sign-release.ps1 -Backup; зашифрованный update-key.bin не подходит)"
}

# открытый ключ, который встроен в программу
$src = [IO.File]::ReadAllText((Join-Path $PSScriptRoot "..\src\update.rs"))
$m = [regex]::Match($src, 'const PUBKEY: \[u8; 72\] = \[([^\]]+)\]')
if (-not $m.Success) { throw "Не нашёл PUBKEY в src\update.rs" }
[byte[]]$pub = [regex]::Matches($m.Groups[1].Value, '0x([0-9A-Fa-f]{2})') | ForEach-Object { [Convert]::ToByte($_.Groups[1].Value, 16) }

# Сверяем подписью, а не байтами X и Y: так проверяется и само закрытое число
$fmtPriv = [System.Security.Cryptography.CngKeyBlobFormat]::EccPrivateBlob
$fmtPub = [System.Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob
$probe = [Text.Encoding]::UTF8.GetBytes("hora restore check")
$signer = New-Object System.Security.Cryptography.ECDsaCng ([System.Security.Cryptography.CngKey]::Import($priv, $fmtPriv))
$checker = New-Object System.Security.Cryptography.ECDsaCng ([System.Security.Cryptography.CngKey]::Import($pub, $fmtPub))
if (-not $checker.VerifyData($probe, $signer.SignData($probe))) {
    throw "Ключ из копии не подходит к открытому ключу программы — не ставлю"
}

$enc = [System.Security.Cryptography.ProtectedData]::Protect($priv, $null, [System.Security.Cryptography.DataProtectionScope]::CurrentUser)
New-Item -ItemType Directory -Force $dir | Out-Null
[IO.File]::WriteAllBytes($file, $enc)
Write-Host "Ключ на месте и подходит к программе: $file"
