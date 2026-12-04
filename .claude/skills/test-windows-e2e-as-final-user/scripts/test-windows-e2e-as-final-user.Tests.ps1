# This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
# If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Copyright (c) 2026 Cristian Rojas Arredondo.
# SPDX-License-Identifier: MPL-2.0

#Requires -Modules Pester

# Prueba de regresión del parseo del envelope de `self uninstall --json`: carga solo
# las definiciones de función del executor (vía AST, sin ejecutar el flujo E2E) y
# verifica que un envelope de release previa (schema 6, sin `failed`) no provoca el
# error de StrictMode que interrumpió `03-cleanup`, y que un esquema incompatible se
# reporta como BLOCKED.

BeforeAll {
    $script:Executor = Join-Path $PSScriptRoot 'test-windows-e2e-as-final-user.ps1'
    $tokens = $null
    $errors = $null
    $ast = [System.Management.Automation.Language.Parser]::ParseFile($script:Executor, [ref]$tokens, [ref]$errors)
    if ($errors -and $errors.Count) { throw ('Sintaxis inválida en el executor: {0}' -f $errors[0].Message) }
    $wanted = @('Assert-True', 'Get-JsonField', 'Get-JsonArray', 'Assert-UninstallEnvelope')
    $functions = $ast.FindAll({ param($node) $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and $wanted -contains $node.Name }, $true)
    foreach ($function in $functions) { Invoke-Expression $function.Extent.Text }
    # Esquema vigente que usa el executor para validar el envelope de uninstall.
    $script:CliSchema = '7'
}

Describe 'Parseo tolerante del envelope de uninstall' {
    It 'Get-JsonArray devuelve vacío ante un envelope sin el campo failed' {
        $envelope = [pscustomobject]@{ status = 'removal_scheduled'; removed = @(); planned = @(); preserved = @(); path_reverted = $true; schema_version = '6' }
        $result = @(Get-JsonArray $envelope 'failed')
        $result.Count | Should -Be 0
    }

    It 'Assert-UninstallEnvelope no lanza con un envelope válido del esquema vigente sin failed' {
        $envelope = [pscustomobject]@{ status = 'removal_scheduled'; removed = @(); planned = @(); preserved = @(); path_reverted = $true; schema_version = '7' }
        { Assert-UninstallEnvelope $envelope } | Should -Not -Throw
    }

    It 'Assert-UninstallEnvelope lanza BLOCKED cuando el schema_version difiere del vigente' {
        $envelope = [pscustomobject]@{ status = 'removal_scheduled'; removed = @(); planned = @(); preserved = @(); path_reverted = $true; schema_version = '6' }
        { Assert-UninstallEnvelope $envelope } | Should -Throw -ExpectedMessage '*BLOCKED*'
    }
}

Describe 'Confirmación de borrado en el store (speech remove --yes)' {
    It 'la invocación speech remove del executor incluye --yes' {
        $executor = Join-Path $PSScriptRoot 'test-windows-e2e-as-final-user.ps1'
        $tokens = $null
        $errors = $null
        $ast = [System.Management.Automation.Language.Parser]::ParseFile($executor, [ref]$tokens, [ref]$errors)
        if ($errors -and $errors.Count) { throw ('Sintaxis inválida en el executor: {0}' -f $errors[0].Message) }
        # Localiza la llamada Invoke-Cli cuyo arreglo de argumentos es @('speech','remove',...)
        # y exige que su lista contenga el flag de confirmación '--yes'.
        $invocations = $ast.FindAll({ param($node) $node -is [System.Management.Automation.Language.CommandAst] -and $node.GetCommandName() -eq 'Invoke-Cli' }, $true)
        $speechRemove = @($invocations | Where-Object { $_.Extent.Text -match "'speech'\s*,\s*'remove'" })
        $speechRemove.Count | Should -BeGreaterOrEqual 1
        $speechRemove[0].Extent.Text | Should -Match "'--yes'"
    }
}