import { readContract } from "viem/actions";
import type { Address, PublicClient } from "viem";
import { abi as vaultAbi } from "../../out/Vault.sol/Vault.json";

export async function vaultBalance(reader: PublicClient, vault: Address, owner: Address) {
  return readContract(reader, {
    address: vault,
    abi: vaultAbi,
    functionName: "balanceOf",
    args: [owner],
  });
}

export async function vaultTotal(reader: PublicClient, vault: Address) {
  return readContract(reader, {
    address: vault,
    abi: vaultAbi,
    functionName: "totalAssets",
  });
}
