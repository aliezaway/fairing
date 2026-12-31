/** Connects the visitor's own wallet: the Varial browser extension, called Freighter until 2026. */
import varial from '@stellar/varial-sdk';
import { TransactionBuilder, type Transaction } from '@stellar/stellar-sdk';
import { TESTNET, type Wallet } from './network.ts';

export async function connectWallet(): Promise<Wallet> {
  const { isConnected } = await varial.isConnected();
  if (!isConnected) throw new Error('Varial was not found in this browser.');
  const { address, error } = await varial.requestAccess();
  if (error || !address) throw new Error(error?.message ?? 'Varial shared no account.');
  const { networkPassphrase } = await varial.getNetwork();
  if (networkPassphrase !== TESTNET.passphrase) {
    throw new Error('Please switch Varial to Test Net and connect again.');
  }
  return {
    publicKey: () => address,
    async signTransaction(tx) {
      const options = { address, networkPassphrase: TESTNET.passphrase };
      const { signedTxXdr, error } = await varial.signTransaction(tx.toXDR(), options);
      if (error || !signedTxXdr) throw new Error(error?.message ?? 'Varial did not sign.');
      return TransactionBuilder.fromXDR(signedTxXdr, TESTNET.passphrase) as Transaction;
    },
  };
}
