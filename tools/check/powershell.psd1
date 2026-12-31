# The settings of PSScriptAnalyzer.
@{
    Severity     = @('ParseError', 'Error', 'Warning')
    ExcludeRules = @(
        # These are for modules that other people import. Ours are scripts.
        'PSUseApprovedVerbs', 'PSUseSingularNouns', 'PSUseShouldProcessForStateChangingFunctions',
        # Our scripts talk to the person who runs them.
        'PSAvoidUsingWriteHost',
        # The lab gives each test the same parameters, also the ones that it does not use.
        'PSReviewUnusedParameter'
    )
    # Windows 11 comes with PowerShell 5.1.
    Rules        = @{ PSUseCompatibleSyntax = @{ Enable = $true; TargetVersions = @('5.1') } }
}
