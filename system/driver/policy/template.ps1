# Makes template.bin, the first half of the driver policy, from the example policy that is inside Windows.
# make.sh does the second half on Linux.
# Usage, in Windows 11 as administrator:
#   powershell -ExecutionPolicy Bypass -File template.ps1 -Out C:\policy
# It changes nothing in Windows. It only writes to the folder of -Out.
param([Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
# The boot loader looks for this number, so keep it.
$id = '{6D0A7F15-2B43-4C9E-8F61-0E57B294D83C}'
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).ProviderPath

$policy = [xml](Get-Content -Raw "$env:windir\schemas\CodeIntegrity\ExamplePolicies\DefaultWindows_Enforced.xml")
$root = $policy.SiPolicy
$root.PolicyID = $id
$root.BasePolicyID = $id
($root.Settings.Setting | Where-Object ValueName -eq 'Name').Value.String = 'Windows on btrfs'

# A signed policy can't have the first and the last one. Without the second, the policy only covers drivers.
$remove = 'Enabled:Unsigned System Integrity Policy', 'Enabled:UMCI', 'Enabled:Allow Supplemental Policies'
$rules = @($root.Rules.Rule | Where-Object Option -in $remove)
if ($rules.Count -ne $remove.Count) { throw "this Windows has another example policy: $($rules.Count) of $($remove.Count) options found" }
$rules | ForEach-Object { [void]$root.Rules.RemoveChild($_) }

function Add-Element($Parent, [string]$Name, [hashtable]$Attributes) {
    $element = $policy.CreateElement($Name, $root.NamespaceURI)
    foreach ($key in $Attributes.Keys) { $element.SetAttribute($key, $Attributes[$key]) }
    $Parent.AppendChild($element)
}
# make.sh puts the hashes of the two real certificates in the place of these numbers.
function Add-Signer([string]$Id, [string]$Name, [string]$Digit) {
    $signer = Add-Element $root.SelectSingleNode("*[local-name()='Signers']") 'Signer' @{ ID = $Id; Name = $Name }
    [void](Add-Element $signer 'CertRoot' @{ Type = 'TBS'; Value = $Digit * 64 })
}
Add-Signer 'ID_SIGNER_POLICY' 'The key that signs this policy' '1'
Add-Signer 'ID_SIGNER_BTRFS' 'The certificate of the btrfs driver' '2'
[void](Add-Element $root.SelectSingleNode("*[local-name()='UpdatePolicySigners']") 'UpdatePolicySigner' @{ SignerId = 'ID_SIGNER_POLICY' })
# 131 is Windows' number for drivers.
$drivers = $root.SelectSingleNode("//*[local-name()='SigningScenario'][@Value='131']//*[local-name()='AllowedSigners']")
[void](Add-Element $drivers 'AllowedSigner' @{ SignerId = 'ID_SIGNER_BTRFS' })

$policy.Save("$Out\policy.xml")
ConvertFrom-CIPolicy -XmlFilePath "$Out\policy.xml" -BinaryFilePath "$Out\template.bin" | Out-Null
Write-Output "Made $Out\template.bin"
