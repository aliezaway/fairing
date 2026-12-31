/** Connects the visitor's own Freighter wallet. */
import freighter from '@stellar/freighter-api';
import { TransactionBuilder, type Transaction } from '@stellar/stellar-sdk';
import { TESTNET, type Wallet } from './network.ts';

export async function connectFreighter(): Promise<Wallet> {
  const { isConnected } = await freighter.isConnected();
  if (!isConnected) throw new Error('Freighter was not found in this browser.');
  const { address, error } = await freighter.requestAccess();
  if (error || !address) throw new Error(error?.message ?? 'Freighter shared no account.');
  const { networkPassphrase } = await freighter.getNetwork();
  if (networkPassphrase !== TESTNET.passphrase) {
    throw new Error('Please switch Freighter to Test Net and connect again.');
  }
  return {
    publicKey: () => address,
    async signTransaction(tx) {
      const options = { address, networkPassphrase: TESTNET.passphrase };
      const { signedTxXdr, error } = await freighter.signTransaction(tx.toXDR(), options);
      if (error || !signedTxXdr) throw new Error(error?.message ?? 'Freighter did not sign.');
      return TransactionBuilder.fromXDR(signedTxXdr, TESTNET.passphrase) as Transaction;
    },
  };
}
