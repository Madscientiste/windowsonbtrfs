# Makes policy.bin beside this file: what Windows allows anyway, and drivers with the certificate in driver.cer.
# key.cer is the one that may sign a newer policy.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
[xml]$policy = Get-Content -Raw "$env:windir\schemas\CodeIntegrity\ExamplePolicies\DefaultWindows_Enforced.xml"
$policy.SiPolicy.PolicyID = $policy.SiPolicy.BasePolicyID = '{6D0A7F15-2B43-4C9E-8F61-0E57B294D83C}'
($policy.SiPolicy.Settings.Setting | Where-Object ValueName -EQ 'Name').Value.String = 'Windows on btrfs'
$xml = "$PSScriptRoot\policy.xml"
$policy.Save($xml)
# 0 is a rule for programs too, and 17 lets other files add to the policy. 6 stays: without it, the firmware remembers the
# policy, and removing the file would stop Windows from starting.
0, 17 | ForEach-Object { Set-RuleOption -FilePath $xml -Option $_ -Delete }
Add-SignerRule -FilePath $xml -CertificatePath driver.cer -Kernel
Add-SignerRule -FilePath $xml -CertificatePath key.cer -Update
ConvertFrom-CIPolicy -XmlFilePath $xml -BinaryFilePath policy.bin
