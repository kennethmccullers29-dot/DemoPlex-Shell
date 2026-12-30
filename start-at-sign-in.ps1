# Starts LongDays as soon as this user signs in, as WacOS does it. Undo: schtasks /delete /tn "LongDays"
$ErrorActionPreference = 'Stop'
$exe = Join-Path $PSScriptRoot 'target\release\longdays.exe'
if (-not (Test-Path $exe)) { throw "not built yet: $exe" }
$user = "$env:USERDOMAIN\$env:USERNAME"
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -Priority 4 -MultipleInstances IgnoreNew
Register-ScheduledTask -TaskName 'LongDays' -Force -Description 'Starts LongDays at sign-in.' `
    -Action (New-ScheduledTaskAction -Execute $exe -WorkingDirectory (Split-Path $exe)) `
    -Trigger (New-ScheduledTaskTrigger -AtLogOn -User $user) -Settings $settings `
    -Principal (New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Limited) | Out-Null
# The task from when this was called Longhorn Days. Only once the new one is there.
Unregister-ScheduledTask 'Longhorn Days' -Confirm:$false -ErrorAction SilentlyContinue
Get-ScheduledTask 'LongDays' | Select-Object TaskName, State
